pub mod a49;
pub mod dsp;
pub mod gui;
pub mod mapping;
pub mod params;

use a49::{A49Event, A49Handle};
use crossbeam_channel::{bounded, Receiver, Sender};
use dsp::convolver::{ensure_starter_irs, load_wav_ir, resample_linear, PartitionedConvolver};
use dsp::doom::{DoomInstrumentKind, DoomSynth};
use dsp::effects::{ChorusEffect, DelayEffect, DriveEffect, ReverbEffect};
use dsp::hardkick::{classic_kit_drum_name, kit_drum_name, HardMode, HardPercEngine};
use dsp::mic::{self, MicRecorder};
use dsp::piano::KettenPiano;
use dsp::sampler::{
    buffer_peak, create_default_hum_sample, detect_pitch_midi, load_wav_sample, midi_note_name,
    save_wav_sample, trim_and_normalize, SampleBuffer, VoiceSampler,
};
use dsp::sf2::{load_soundfont, LoadedSf2, Sf2Engine, Sf2PresetInfo};
use dsp::shaper::{InstrumentShaper, ShaperParams};
use dsp::versatile::{VersatileKind, VersatileSynth};
use mapping::{
    ControlSource, KnobFilterResult, KnobTouchFilter, LearnController, MappingConfig, ParamBridge,
    TargetAction, TargetParam, NUM_TARGET_PARAMS,
};
use nih_plug::prelude::*;
use nih_plug_egui::create_egui_editor;
use parking_lot::Mutex;
use params::{KettenParams, SoundSource, SourceCategory};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub enum DialogResult {
    IrPicked(PathBuf),
    Sf2Picked(PathBuf),
    SamplePicked(PathBuf),
    ProfileSavePicked(PathBuf),
    ProfileLoadPicked(PathBuf),
}

#[derive(Clone, Debug)]
pub struct SampleStatus {
    pub loaded_name: String,
    pub loaded_path: String,
    pub detected_root: u8,
    pub detected_hz: f32,
    pub length_secs: f32,
    pub message: String,
}

impl Default for SampleStatus {
    fn default() -> Self {
        Self {
            loaded_name: "Ketten Hum (C3)".to_string(),
            loaded_path: String::new(),
            detected_root: 48,
            detected_hz: 130.81,
            length_secs: 1.6,
            message: "Klaar! Klik ● Rec Stem of laad een .wav bestand.".to_string(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct IrStatus {
    pub loaded_name: String,
    pub loaded_path: String,
    pub info_text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Sf2Status {
    pub loaded_name: String,
    pub loaded_path: String,
    pub presets: Vec<Sf2PresetInfo>,
    pub selected_preset: usize,
    pub message: String,
}

pub enum AudioCommand {
    SwapConvolver(PartitionedConvolver),
    SwapSf2(LoadedSf2),
    SelectSf2Preset { bank: i32, program: i32 },
    SwapSample(SampleBuffer),
    StartSampleRec,
    StopSampleRec,
    ToggleBypass(TargetAction),
    PlayTestChord,
}

#[derive(Clone, Debug, Default)]
pub struct LoopStationState {
    pub loop_enabled: bool,
    pub initial_recording: bool,
    pub loop_start_sec: Option<f64>,
    pub loop_end_sec: Option<f64>,
    pub live_playing: bool,
    pub live_recording: bool,
    pub live_pos_sec: f64,
    pub live_reaper_loop_active: bool,
}

impl LoopStationState {
    pub fn toggle_loop(&mut self) -> (&'static str, &'static str, Vec<(String, Option<f32>)>) {
        if !self.loop_enabled {
            self.loop_enabled = true;
            self.initial_recording = false;
            self.loop_start_sec = None;
            self.loop_end_sec = None;
            let mut cmds = vec![
                ("/action/40503".to_string(), None), // MIDI overdub mode
                ("/action/40634".to_string(), None), // Remove old loop points
            ];
            if !self.live_reaper_loop_active {
                cmds.push(("/repeat".to_string(), Some(1.0)));
            }
            ("LOOP AAN", "Druk REC = start", cmds)
        } else {
            self.loop_enabled = false;
            self.initial_recording = false;
            self.loop_start_sec = None;
            self.loop_end_sec = None;
            let cmds = vec![
                ("/repeat".to_string(), Some(1.0)),
                ("/action/40634".to_string(), None),
            ];
            ("LOOP UIT", "Normale modus", cmds)
        }
    }

    pub fn press_record(&mut self) -> (&'static str, &'static str, Vec<(String, Option<f32>)>) {
        if !self.loop_enabled {
            let l2 = if self.live_recording {
                "Stop opname"
            } else {
                "Opname aan"
            };
            return ("REC", l2, vec![("/record".to_string(), Some(1.0))]);
        }

        if self.initial_recording {
            // Close the initial loop, return to start, and immediately start looping playback
            let start = self.loop_start_sec.unwrap_or(0.0);
            let end = self.live_pos_sec.max(start + 0.25);
            self.loop_end_sec = Some(end);
            self.initial_recording = false;
            self.live_recording = false;
            self.live_playing = true;
            let cmds = vec![
                ("/loop/start/time".to_string(), Some(start as f32)),
                ("/loop/end/time".to_string(), Some(end as f32)),
                ("/record".to_string(), Some(1.0)),
                ("/time".to_string(), Some(start as f32)),
                ("/play".to_string(), Some(1.0)),
            ];
            ("LOOP SPEELT", "REC = overdub", cmds)
        } else if self.loop_end_sec.is_none() && !self.live_recording {
            // First REC in Loop mode: record the initial phrase from current position
            let start = self.live_pos_sec.max(0.0);
            self.loop_start_sec = Some(start);
            self.initial_recording = true;
            self.live_recording = true;
            let cmds = vec![
                ("/action/40503".to_string(), None),
                ("/loop/start/time".to_string(), Some(start as f32)),
                ("/record".to_string(), Some(1.0)),
            ];
            ("LOOP OPNAME", "REC = sluit loop", cmds)
        } else if !self.live_recording {
            // Punch INTO MIDI overdub over the active loop
            self.live_recording = true;
            let cmds = vec![
                ("/action/40503".to_string(), None),
                ("/record".to_string(), Some(1.0)),
            ];
            ("OVERDUB AAN", "REC = stop dub", cmds)
        } else {
            // Punch OUT of overdub while keeping loop playback running
            self.live_recording = false;
            (
                "LOOP SPEELT",
                "REC = overdub",
                vec![("/record".to_string(), Some(1.0))],
            )
        }
    }

    pub fn on_stop(&mut self) {
        self.initial_recording = false;
    }

    pub fn status_badge(&self) -> Option<&'static str> {
        if !self.loop_enabled {
            return None;
        }
        if self.initial_recording {
            Some("LOOP: OPNAME")
        } else if self.live_recording {
            Some("LOOP: OVERDUB")
        } else if self.loop_end_sec.is_some() {
            Some("LOOP: SPEELT")
        } else {
            Some("LOOP: KLAAR")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxSlot {
    Drive = 0,
    Ir = 1,
    Chorus = 2,
    Delay = 3,
    Reverb = 4,
}

impl FxSlot {
    pub const ALL: &[FxSlot] = &[
        Self::Drive,
        Self::Ir,
        Self::Chorus,
        Self::Delay,
        Self::Reverb,
    ];

    pub fn from_index(idx: usize) -> Self {
        match idx % 5 {
            0 => Self::Drive,
            1 => Self::Ir,
            2 => Self::Chorus,
            3 => Self::Delay,
            _ => Self::Reverb,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Drive => "DRIVE",
            Self::Ir => "GP-5 IR",
            Self::Chorus => "CHORUS",
            Self::Delay => "DELAY",
            Self::Reverb => "REVERB",
        }
    }

    pub fn bypass_action(self) -> TargetAction {
        match self {
            Self::Drive => TargetAction::ToggleDriveBypass,
            Self::Ir => TargetAction::ToggleIrBypass,
            Self::Chorus => TargetAction::ToggleChorusBypass,
            Self::Delay => TargetAction::ToggleDelayBypass,
            Self::Reverb => TargetAction::ToggleReverbBypass,
        }
    }

    pub fn items(self) -> &'static [FxNavItem] {
        match self {
            Self::Drive => &[
                FxNavItem::ToggleBypass,
                FxNavItem::Param(TargetParam::DriveAmount),
                FxNavItem::Param(TargetParam::DriveTone),
            ],
            Self::Ir => &[
                FxNavItem::ToggleBypass,
                FxNavItem::IrFile,
                FxNavItem::Param(TargetParam::IrMix),
                FxNavItem::Param(TargetParam::IrLowCut),
                FxNavItem::Param(TargetParam::IrHighCut),
            ],
            Self::Chorus => &[
                FxNavItem::ToggleBypass,
                FxNavItem::Param(TargetParam::ChorusRate),
                FxNavItem::Param(TargetParam::ChorusDepth),
                FxNavItem::Param(TargetParam::ChorusMix),
            ],
            Self::Delay => &[
                FxNavItem::ToggleBypass,
                FxNavItem::Param(TargetParam::DelayTime),
                FxNavItem::Param(TargetParam::DelayFeedback),
                FxNavItem::Param(TargetParam::DelayMix),
            ],
            Self::Reverb => &[
                FxNavItem::ToggleBypass,
                FxNavItem::Param(TargetParam::ReverbSize),
                FxNavItem::Param(TargetParam::ReverbDamping),
                FxNavItem::Param(TargetParam::ReverbMix),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxNavItem {
    ToggleBypass,
    IrFile,
    Param(TargetParam),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FxClickAction {
    ToggleBypass(TargetAction, bool),
    SetEditing(FxNavItem, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxRotateAction {
    FocusItem(FxNavItem),
    AdjustItem(FxNavItem, i8),
    FxDisabled,
}

#[derive(Clone, Debug, Default)]
pub struct FxNavState {
    pub selected_fx: usize,
    pub selected_item: usize,
    pub editing: bool,
    pub fx_enabled_mask: u8,
}

impl FxNavState {
    pub fn current_slot(&self) -> FxSlot {
        FxSlot::from_index(self.selected_fx)
    }

    pub fn is_fx_enabled(&self, fx_idx: usize) -> bool {
        (self.fx_enabled_mask & (1u8 << (fx_idx % 5))) != 0
    }

    pub fn is_current_fx_enabled(&self) -> bool {
        self.is_fx_enabled(self.selected_fx)
    }

    pub fn current_item(&self) -> FxNavItem {
        let items = self.current_slot().items();
        items
            .get(self.selected_item.min(items.len().saturating_sub(1)))
            .copied()
            .unwrap_or(FxNavItem::ToggleBypass)
    }

    pub fn focused_param(&self) -> Option<TargetParam> {
        match self.current_item() {
            FxNavItem::Param(t) => Some(t),
            _ => None,
        }
    }

    pub fn step_fx(&mut self, dir: isize) {
        self.editing = false;
        self.selected_item = 0;
        self.selected_fx = (self.selected_fx as isize + dir).rem_euclid(5) as usize;
    }

    pub fn on_back_or_up(&mut self) {
        if self.editing {
            self.editing = false;
        } else {
            self.selected_item = 0;
        }
    }

    pub fn on_click(&mut self) -> FxClickAction {
        let slot = self.current_slot();
        if self.selected_item == 0 {
            let bit = 1u8 << self.selected_fx;
            let now_on = (self.fx_enabled_mask & bit) == 0;
            if now_on {
                self.fx_enabled_mask |= bit;
            } else {
                self.fx_enabled_mask &= !bit;
            }
            self.editing = false;
            FxClickAction::ToggleBypass(slot.bypass_action(), now_on)
        } else {
            self.editing = !self.editing;
            FxClickAction::SetEditing(self.current_item(), self.editing)
        }
    }

    pub fn on_rotate(&mut self, dir: i8) -> FxRotateAction {
        if self.editing {
            return FxRotateAction::AdjustItem(self.current_item(), dir);
        }
        if !self.is_current_fx_enabled() {
            return FxRotateAction::FxDisabled;
        }
        let len = self.current_slot().items().len() as isize;
        self.selected_item = (self.selected_item as isize + dir as isize).rem_euclid(len) as usize;
        FxRotateAction::FocusItem(self.current_item())
    }
}

pub const SCOPE_LEN: usize = 1024;

/// Lock-free ring buffer feeding the live GUI Oscilloscope & FFT Spectrum Visualizer.
/// Audio-thread writes are single relaxed atomic stores (zero allocations, zero locks).
pub struct ScopeBuffer {
    samples: Box<[AtomicU32; SCOPE_LEN]>,
    write_pos: AtomicUsize,
}

impl Default for ScopeBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl ScopeBuffer {
    pub fn new() -> Self {
        let v: Vec<AtomicU32> = (0..SCOPE_LEN).map(|_| AtomicU32::new(0)).collect();
        let boxed_slice = v.into_boxed_slice();
        let samples: Box<[AtomicU32; SCOPE_LEN]> = boxed_slice
            .try_into()
            .unwrap_or_else(|_| unreachable!("SCOPE_LEN mismatch"));
        Self {
            samples,
            write_pos: AtomicUsize::new(0),
        }
    }

    #[inline]
    pub fn push(&self, sample: f32) {
        let idx = self.write_pos.load(Ordering::Relaxed);
        self.samples[idx].store(sample.to_bits(), Ordering::Relaxed);
        self.write_pos
            .store((idx + 1) & (SCOPE_LEN - 1), Ordering::Relaxed);
    }

    pub fn read_ordered(&self, out: &mut [f32; SCOPE_LEN]) {
        let head = self.write_pos.load(Ordering::Relaxed);
        for (i, slot) in out.iter_mut().enumerate() {
            let idx = (head + i) & (SCOPE_LEN - 1);
            *slot = f32::from_bits(self.samples[idx].load(Ordering::Relaxed));
        }
    }
}

pub struct SharedState {
    pub a49: A49Handle,
    pub loop_station: Mutex<LoopStationState>,
    pub fx_nav: Mutex<FxNavState>,
    pub scope: ScopeBuffer,
    pub mapping: Mutex<MappingConfig>,
    pub mapping_dirty: AtomicBool,
    pub learn: Mutex<LearnController>,
    pub knob_filter: Mutex<KnobTouchFilter>,
    pub bridge: ParamBridge,
    pub ir_status: Mutex<IrStatus>,
    pub sf2_status: Mutex<Sf2Status>,
    pub sample_status: Mutex<SampleStatus>,
    pub selected_mic: Mutex<String>,
    pub active_mic_rec: Mutex<Option<MicRecorder>>,
    pub mic_err_tx: Sender<String>,
    pub mic_err_rx: Receiver<String>,
    pub rec_finish_tx: Mutex<Option<Sender<(Vec<f32>, Vec<f32>, f32)>>>,
    pub sampler_recording: AtomicBool,
    pub sampler_rec_secs: AtomicF32,
    pub sampler_root_note: AtomicU8,
    pub sampler_loop: AtomicBool,
    pub sampler_auto_root: AtomicBool,
    pub input_peak: Arc<AtomicF32>,
    pub mic_live_secs: Arc<AtomicF32>,
    pub last_midi_info: Mutex<String>,
    pub active_voices: AtomicU32,
    pub desired_source: AtomicU8,
    pub source_dirty: AtomicBool,
    pub source_ctrl_ms: AtomicU64,
    pub source_started_at: Instant,
    pub sample_rate: AtomicF32,
    pub peak_l: AtomicF32,
    pub peak_r: AtomicF32,
    pub audio_cmd_tx: Sender<AudioCommand>,
    pub audio_cmd_rx: Receiver<AudioCommand>,
    pub dialog_tx: Sender<DialogResult>,
    pub dialog_rx: Receiver<DialogResult>,
    pub pending_bypass_toggles: Mutex<Vec<TargetAction>>,
}

impl SharedState {
    pub fn new(initial_mapping_json: &str, params: &KettenParams) -> Self {
        let cfg = MappingConfig::from_json(initial_mapping_json).unwrap_or_default();
        let (audio_cmd_tx, audio_cmd_rx) = bounded(32);
        let (dialog_tx, dialog_rx) = bounded(16);
        let (mic_err_tx, mic_err_rx) = bounded(8);
        let defaults = std::array::from_fn(|i| {
            TargetParam::ALL
                .get(i)
                .map(|&t| params.float_param(t).default_normalized_value())
                .unwrap_or(0.5)
        });

        Self {
            a49: A49Handle::spawn(true),
            loop_station: Mutex::new(LoopStationState::default()),
            fx_nav: Mutex::new(FxNavState::default()),
            scope: ScopeBuffer::new(),
            mapping: Mutex::new(cfg),
            mapping_dirty: AtomicBool::new(false),
            learn: Mutex::new(LearnController::default()),
            knob_filter: Mutex::new(KnobTouchFilter::new()),
            bridge: ParamBridge::from_defaults(defaults),
            ir_status: Mutex::new(IrStatus {
                loaded_name: String::new(),
                loaded_path: String::new(),
                info_text: "Drop .wav IRs in assets/irs/".to_string(),
            }),
            sf2_status: Mutex::new(Sf2Status::default()),
            sample_status: Mutex::new(SampleStatus::default()),
            selected_mic: Mutex::new(String::new()),
            active_mic_rec: Mutex::new(None),
            mic_err_tx,
            mic_err_rx,
            rec_finish_tx: Mutex::new(None),
            sampler_recording: AtomicBool::new(false),
            sampler_rec_secs: AtomicF32::new(0.0),
            sampler_root_note: AtomicU8::new(48),
            sampler_loop: AtomicBool::new(true),
            sampler_auto_root: AtomicBool::new(true),
            input_peak: Arc::new(AtomicF32::new(0.0)),
            mic_live_secs: Arc::new(AtomicF32::new(0.0)),
            last_midi_info: Mutex::new("Wacht op MIDI noten...".to_string()),
            active_voices: AtomicU32::new(0),
            desired_source: AtomicU8::new(params.source.value().to_index()),
            source_dirty: AtomicBool::new(false),
            source_ctrl_ms: AtomicU64::new(0),
            source_started_at: Instant::now(),
            sample_rate: AtomicF32::new(48_000.0),
            peak_l: AtomicF32::new(0.0),
            peak_r: AtomicF32::new(0.0),
            audio_cmd_tx,
            audio_cmd_rx,
            dialog_tx,
            dialog_rx,
            pending_bypass_toggles: Mutex::new(Vec::new()),
        }
    }

    pub fn trigger_test_chord(&self) {
        let _ = self.audio_cmd_tx.try_send(AudioCommand::PlayTestChord);
    }

    pub fn request_start_recording(&self) {
        self.sampler_recording.store(true, Ordering::Relaxed);
        self.sampler_rec_secs.store(0.0, Ordering::Relaxed);
        let mic_name = self.selected_mic.lock().clone();
        if mic_name.is_empty() {
            self.a49.show_oled(0, "OPNEMEN...", "REAPER Track In");
            self.sample_status.lock().message =
                "Opnemen via REAPER Track In...".to_string();
            let _ = self.audio_cmd_tx.try_send(AudioCommand::StartSampleRec);
            return;
        }

        let finish_tx = self.rec_finish_tx.lock().clone();
        if let Some(tx) = finish_tx {
            let rec = MicRecorder::start(
                &mic_name,
                10.0,
                Arc::clone(&self.input_peak),
                Arc::clone(&self.mic_live_secs),
                tx,
                self.mic_err_tx.clone(),
            );
            *self.active_mic_rec.lock() = Some(rec);
            self.sample_status.lock().message = format!("Opnemen via: {mic_name}...");
            self.a49.show_oled(0, "OPNEMEN...", "Hum in mic!");
        } else {
            self.sampler_recording.store(false, Ordering::Relaxed);
            self.sample_status.lock().message = "Opname worker niet beschikbaar.".to_string();
        }
    }

    pub fn request_stop_recording(&self) {
        self.sampler_recording.store(false, Ordering::Relaxed);
        self.a49.show_oled(0, "VERWERKEN...", "Trim & pitch");
        if let Some(rec) = self.active_mic_rec.lock().take() {
            rec.stop();
        } else {
            let _ = self.audio_cmd_tx.try_send(AudioCommand::StopSampleRec);
        }
    }

    pub fn request_load_sample(self: &Arc<Self>, path: PathBuf) {
        let sr = self.sample_rate.load(Ordering::Relaxed).max(8000.0);
        let tx = self.audio_cmd_tx.clone();
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("ketten-load-sample".to_string())
            .spawn(move || match load_wav_sample(&path, sr) {
                Ok(buf) => {
                    let root = buf.detected_root;
                    let hz = buf.detected_hz;
                    let len_s = buf.length_secs();
                    let name = buf.name.clone();
                    if me.sampler_auto_root.load(Ordering::Relaxed) {
                        me.sampler_root_note.store(root, Ordering::Relaxed);
                    }
                    {
                        let mut st = me.sample_status.lock();
                        st.loaded_name = name.clone();
                        st.loaded_path = buf.path.clone();
                        st.detected_root = root;
                        st.detected_hz = hz;
                        st.length_secs = len_s;
                        st.message = format!(
                            "Geladen: {name} · {} ({hz:.0} Hz) · {len_s:.2}s",
                            midi_note_name(root)
                        );
                    }
                    me.a49
                        .show_oled(0, "SAMPLE", format!("{name} ({})", midi_note_name(root)));
                    let _ = tx.try_send(AudioCommand::SwapSample(buf));
                }
                Err(e) => {
                    me.sample_status.lock().message = e;
                }
            })
            .ok();
    }

    pub fn spawn_open_sample_dialog(&self) {
        let tx = self.dialog_tx.clone();
        let start = dsp::samples_dir();
        let _ = std::fs::create_dir_all(&start);
        std::thread::spawn(move || {
            let dlg = rfd::FileDialog::new()
                .set_title("Kies stemopname of .wav sample")
                .set_directory(start)
                .add_filter("WAV Audio", &["wav", "WAV"]);
            if let Some(p) = dlg.pick_file() {
                let _ = tx.try_send(DialogResult::SamplePicked(p));
            }
        });
    }

    pub fn set_source_from_gui(&self, src: SoundSource) {
        self.desired_source.store(src.to_index(), Ordering::Relaxed);
        self.source_dirty.store(false, Ordering::Release);
        self.source_ctrl_ms.store(0, Ordering::Release);
        self.a49.show_oled(0, "BRON", src.oled_name());
    }

    pub fn step_source(&self, dir: isize) -> SoundSource {
        let all = SoundSource::ALL;
        let len = all.len() as isize;
        let cur_src = SoundSource::from_index(self.desired_source.load(Ordering::Relaxed));
        let cur_pos = all.iter().position(|&s| s == cur_src).unwrap_or(0) as isize;
        let next = all[(cur_pos + dir).rem_euclid(len) as usize];
        self.desired_source.store(next.to_index(), Ordering::Relaxed);
        let now_ms = (self.source_started_at.elapsed().as_millis() as u64).max(1);
        self.source_ctrl_ms.store(now_ms, Ordering::Release);
        self.source_dirty.store(true, Ordering::Release);
        self.a49
            .show_oled(0, next.category().label(), next.oled_name());
        next
    }

    pub fn step_category(&self, dir: isize) -> SoundSource {
        let cats = SourceCategory::ALL;
        let len = cats.len() as isize;
        let cur_src = SoundSource::from_index(self.desired_source.load(Ordering::Relaxed));
        let cur_cat = cur_src.category();
        let cur_pos = cats.iter().position(|&c| c == cur_cat).unwrap_or(0) as isize;
        let next_cat = cats[(cur_pos + dir).rem_euclid(len) as usize];
        let next = SoundSource::for_category(next_cat)
            .first()
            .copied()
            .unwrap_or(SoundSource::Piano);
        self.desired_source.store(next.to_index(), Ordering::Relaxed);
        let now_ms = (self.source_started_at.elapsed().as_millis() as u64).max(1);
        self.source_ctrl_ms.store(now_ms, Ordering::Release);
        self.source_dirty.store(true, Ordering::Release);
        self.a49.show_oled(0, next_cat.label(), next.oled_name());
        next
    }

    pub fn take_dirty_source(&self) -> Option<SoundSource> {
        if self.source_dirty.swap(false, Ordering::AcqRel) {
            Some(SoundSource::from_index(
                self.desired_source.load(Ordering::Relaxed),
            ))
        } else {
            None
        }
    }

    pub fn effective_source(&self, host_source: SoundSource) -> SoundSource {
        let stamp = self.source_ctrl_ms.load(Ordering::Acquire);
        let hold = self.source_dirty.load(Ordering::Acquire)
            || (stamp > 0
                && (self.source_started_at.elapsed().as_millis() as u64).saturating_sub(stamp)
                    < 400);
        if hold {
            SoundSource::from_index(self.desired_source.load(Ordering::Relaxed))
        } else {
            self.desired_source
                .store(host_source.to_index(), Ordering::Relaxed);
            host_source
        }
    }

    pub fn request_load_ir(self: &Arc<Self>, path: PathBuf) {
        let sr = self.sample_rate.load(Ordering::Relaxed).max(8000.0);
        let tx = self.audio_cmd_tx.clone();
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("ketten-load-ir".to_string())
            .spawn(move || match load_wav_ir(&path, sr) {
                Ok(data) => {
                    let info = format!(
                        "{}ch · {} Hz · {} samp",
                        data.num_channels, data.sample_rate, data.length_samples
                    );
                    {
                        let mut st = me.ir_status.lock();
                        st.loaded_name = data.name.clone();
                        st.loaded_path = data.path.clone();
                        st.info_text = info;
                    }
                    me.a49.show_oled(0, "GP-5 IR", data.name);
                    let _ = tx.try_send(AudioCommand::SwapConvolver(data.convolver));
                }
                Err(e) => {
                    me.ir_status.lock().info_text = e;
                }
            })
            .ok();
    }

    pub fn request_load_sf2(self: &Arc<Self>, path: PathBuf) {
        let sr = self.sample_rate.load(Ordering::Relaxed).max(8000.0);
        let tx = self.audio_cmd_tx.clone();
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("ketten-load-sf2".to_string())
            .spawn(move || match load_soundfont(&path, sr) {
                Ok(data) => {
                    let count = data.presets.len();
                    {
                        let mut st = me.sf2_status.lock();
                        st.loaded_name = data.name.clone();
                        st.loaded_path = data.path.clone();
                        st.presets = data.presets.clone();
                        st.selected_preset = 0;
                        st.message = format!("Geladen: {} ({} presets)", data.name, count);
                    }
                    me.a49.show_oled(0, "SF2", data.name.clone());
                    let _ = tx.try_send(AudioCommand::SwapSf2(data));
                }
                Err(e) => {
                    me.sf2_status.lock().message = e;
                }
            })
            .ok();
    }

    pub fn request_select_sf2_preset(&self, idx: usize) {
        let choice = {
            let mut st = self.sf2_status.lock();
            if let Some(p) = st.presets.get(idx).cloned() {
                st.selected_preset = idx;
                st.message = format!("Preset: {}", p.name);
                Some(p)
            } else {
                None
            }
        };
        if let Some(p) = choice {
            self.a49.show_oled(0, "SF2 Preset", p.name.clone());
            let _ = self.audio_cmd_tx.try_send(AudioCommand::SelectSf2Preset {
                bank: p.bank,
                program: p.program,
            });
        }
    }

    pub fn step_ir(self: &Arc<Self>, dir: isize) {
        let dir_path = dsp::irs_dir();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir_path)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x.eq_ignore_ascii_case("wav"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        if files.is_empty() {
            return;
        }
        let cur = self.ir_status.lock().loaded_path.clone();
        let cur_idx = files
            .iter()
            .position(|p| p.to_string_lossy() == cur)
            .unwrap_or(0) as isize;
        let next = (cur_idx + dir).rem_euclid(files.len() as isize) as usize;
        self.request_load_ir(files[next].clone());
    }

    pub fn step_sf2_preset(&self, dir: isize) {
        let (len, cur) = {
            let st = self.sf2_status.lock();
            (st.presets.len(), st.selected_preset as isize)
        };
        if len == 0 {
            return;
        }
        let next = (cur + dir).rem_euclid(len as isize) as usize;
        self.request_select_sf2_preset(next);
    }

    pub fn trigger_button_action(self: &Arc<Self>, btn_id: u8) {
        let (osc_enabled, osc_target, action) = {
            let cfg = self.mapping.lock();
            (
                cfg.osc_enabled,
                cfg.osc_target.clone(),
                cfg.find_button(btn_id).map(|b| b.action.clone()),
            )
        };

        if btn_id == a49::BTN_LOOP {
            let (l1, l2, cmds, enabled) = {
                let mut ls = self.loop_station.lock();
                let (l1, l2, cmds) = ls.toggle_loop();
                (l1, l2, cmds, ls.loop_enabled)
            };
            self.a49.set_led(a49::BTN_LOOP, enabled);
            self.a49.show_oled(0, l1, l2);
            if osc_enabled {
                self.a49.send_osc_sequence(&osc_target, cmds, 18);
            }
            return;
        }

        if btn_id == a49::BTN_REC {
            let (l1, l2, cmds) = self.loop_station.lock().press_record();
            self.a49.show_oled(0, l1, l2);
            if osc_enabled {
                self.a49.send_osc_sequence(&osc_target, cmds, 18);
            }
            return;
        }

        if btn_id == a49::BTN_STOP {
            self.loop_station.lock().on_stop();
        }

        if btn_id == a49::BTN_ENCODER_PRESS {
            let (slot_name, click_res, editing_now) = {
                let mut nav = self.fx_nav.lock();
                let slot_name = nav.current_slot().name();
                let res = nav.on_click();
                (slot_name, res, nav.editing)
            };
            match click_res {
                FxClickAction::ToggleBypass(act, now_on) => {
                    self.pending_bypass_toggles.lock().push(act);
                    let l1 = format!(
                        "{slot_name} [{}]",
                        if now_on { "AAN" } else { "UIT" }
                    );
                    let l2 = if now_on {
                        "Draai = params"
                    } else {
                        "Uitgeschakeld"
                    };
                    self.a49.show_oled(0, l1, l2);
                }
                FxClickAction::SetEditing(FxNavItem::IrFile, is_ed) => {
                    let ir_name = self.ir_status.lock().loaded_name.clone();
                    if is_ed {
                        self.a49.show_oled(0, "* IR BESTAND *", ir_name);
                    } else {
                        self.a49.show_oled(0, "IR BESTAND", "Opgeslagen");
                    }
                }
                FxClickAction::SetEditing(FxNavItem::Param(t), is_ed) => {
                    let _ = editing_now;
                    if is_ed {
                        self.a49
                            .show_oled(0, format!("* {} *", t.label()), "Draai = aanpassen");
                    } else {
                        self.a49
                            .show_oled(0, format!("{slot_name}: {}", t.label()), "Opgeslagen");
                    }
                }
                FxClickAction::SetEditing(FxNavItem::ToggleBypass, _) => {}
            }
            return;
        }

        if btn_id == a49::BTN_METRO {
            let next_metro = !self.a49.status.lock().metro_led;
            self.a49.set_led(a49::BTN_METRO, next_metro);
        }

        let Some(action) = action else {
            return;
        };

        match action {
            TargetAction::ReaperOsc {
                label,
                osc_addr,
                value,
            } => {
                self.a49.show_oled(0, "REAPER", label);
                if osc_enabled {
                    self.a49.send_osc(&osc_target, &osc_addr, value);
                }
            }
            TargetAction::NextIr => self.step_ir(1),
            TargetAction::PrevIr => self.step_ir(-1),
            TargetAction::NextSf2Preset => self.step_sf2_preset(1),
            TargetAction::PrevSf2Preset => self.step_sf2_preset(-1),
            TargetAction::ToggleIrBypass
            | TargetAction::ToggleReverbBypass
            | TargetAction::ToggleDriveBypass
            | TargetAction::ToggleChorusBypass
            | TargetAction::ToggleDelayBypass => {
                self.pending_bypass_toggles.lock().push(action);
            }
        }
    }

    pub fn spawn_open_ir_dialog(&self) {
        let tx = self.dialog_tx.clone();
        let start = dsp::irs_dir();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new()
                .set_title("Kies Valeton GP-5 Impulse Response (.wav)")
                .add_filter("WAV Impulse Response", &["wav", "WAV"]);
            if start.exists() {
                dlg = dlg.set_directory(start);
            }
            if let Some(p) = dlg.pick_file() {
                let _ = tx.try_send(DialogResult::IrPicked(p));
            }
        });
    }

    pub fn spawn_open_sf2_dialog(&self) {
        let tx = self.dialog_tx.clone();
        let start = dsp::soundfonts_dir();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new()
                .set_title("Kies SoundFont 2 (.sf2)")
                .add_filter("SoundFont 2", &["sf2", "SF2"]);
            if start.exists() {
                dlg = dlg.set_directory(start);
            }
            if let Some(p) = dlg.pick_file() {
                let _ = tx.try_send(DialogResult::Sf2Picked(p));
            }
        });
    }

    pub fn spawn_save_profile_dialog(&self) {
        let tx = self.dialog_tx.clone();
        let start = dsp::profiles_dir();
        let _ = std::fs::create_dir_all(&start);
        std::thread::spawn(move || {
            let dlg = rfd::FileDialog::new()
                .set_title("Bewaar A49 Mapping Profiel")
                .set_directory(start)
                .set_file_name("mijn_a49_profiel.json")
                .add_filter("Ketten Profiel JSON", &["json"]);
            if let Some(p) = dlg.save_file() {
                let _ = tx.try_send(DialogResult::ProfileSavePicked(p));
            }
        });
    }

    pub fn spawn_open_profile_dialog(&self) {
        let tx = self.dialog_tx.clone();
        let start = dsp::profiles_dir();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new()
                .set_title("Laad A49 Mapping Profiel")
                .add_filter("Ketten Profiel JSON", &["json"]);
            if start.exists() {
                dlg = dlg.set_directory(start);
            }
            if let Some(p) = dlg.pick_file() {
                let _ = tx.try_send(DialogResult::ProfileLoadPicked(p));
            }
        });
    }
}

pub struct KettenRack {
    params: Arc<KettenParams>,
    shared: Arc<SharedState>,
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
    ctrl_smooth: [f32; NUM_TARGET_PARAMS],
    smooth_alpha: f32,
    sample_rate: f32,
    last_source: SoundSource,
    test_chord_remaining: usize,
    test_chord_notes: [u8; 4],
    test_chord_len: usize,
    // Rhythmic test sequencer for Hardstyle / Frenchcore kicks, Perc Kit & Voice Sampler
    test_seq_active: bool,
    test_seq_step: usize,
    test_seq_counter: usize,
    test_seq_interval: usize,
    test_seq_notes: [u8; 4],
    test_seq_len: usize,
    rec_finish_tx: Sender<(Vec<f32>, Vec<f32>, f32)>,
    peak_decay: f32,
    last_playing: bool,
    last_recording: bool,
    last_dash_key: (u8, u16, u8),
}

impl Default for KettenRack {
    fn default() -> Self {
        let params = Arc::new(KettenParams::default());
        let initial_json = params.mapping_json.lock().clone();
        let shared = Arc::new(SharedState::new(&initial_json, &params));

        // Pre-spawn background worker to process finished vocal recordings off the audio thread
        let (rec_finish_tx, rec_finish_rx) = bounded::<(Vec<f32>, Vec<f32>, f32)>(2);
        *shared.rec_finish_tx.lock() = Some(rec_finish_tx.clone());
        let shared_rec = Arc::clone(&shared);
        let last_sample_param = Arc::clone(&params.last_sample_path);
        std::thread::Builder::new()
            .name("ketten-rec-worker".to_string())
            .spawn(move || {
                while let Ok((raw_l, raw_r, rec_sr)) = rec_finish_rx.recv() {
                    shared_rec.sampler_recording.store(false, Ordering::Relaxed);

                    // Silence guard: NEVER overwrite a working sample with empty 0% digital silence!
                    let raw_peak = buffer_peak(&raw_l, &raw_r);
                    if raw_l.is_empty() || raw_peak < 0.002 {
                        shared_rec.sample_status.lock().message =
                            "Geen microfoonsignaal (0%)! Kies een andere Mic (bijv. WEB CAM of UMC IN 1) of stuur mic naar REAPER track."
                                .to_string();
                        shared_rec
                            .a49
                            .show_oled(0, "GEEN MIC", "Kies andere mic");
                        continue;
                    }

                    let host_sr = shared_rec.sample_rate.load(Ordering::Relaxed).max(8000.0);
                    let res_l = resample_linear(&raw_l, rec_sr as u32, host_sr);
                    let res_r = resample_linear(&raw_r, rec_sr as u32, host_sr);
                    let (trimmed_l, trimmed_r) = trim_and_normalize(&res_l, &res_r, host_sr);
                    let mono: Vec<f32> = trimmed_l
                        .iter()
                        .zip(trimmed_r.iter())
                        .map(|(a, b)| 0.5 * (a + b))
                        .collect();
                    let (root, hz) = detect_pitch_midi(&mono, host_sr);

                    let samples_dir = dsp::samples_dir();
                    let _ = std::fs::create_dir_all(&samples_dir);
                    let mut idx = 1usize;
                    let save_path = loop {
                        let candidate = samples_dir.join(format!("voice_take_{idx:03}.wav"));
                        if !candidate.exists() {
                            break candidate;
                        }
                        idx += 1;
                    };
                    let name = save_path
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "voice_take".to_string());
                    let saved_ok = save_wav_sample(&save_path, &trimmed_l, &trimmed_r, host_sr as u32);
                    let len_s = trimmed_l.len() as f32 / host_sr.max(8000.0);
                    let path_str = save_path.to_string_lossy().to_string();

                    if saved_ok.is_ok() {
                        *last_sample_param.lock() = path_str.clone();
                    }
                    if shared_rec.sampler_auto_root.load(Ordering::Relaxed) {
                        shared_rec.sampler_root_note.store(root, Ordering::Relaxed);
                    }
                    {
                        let mut st = shared_rec.sample_status.lock();
                        st.loaded_name = name.clone();
                        st.loaded_path = path_str.clone();
                        st.detected_root = root;
                        st.detected_hz = hz;
                        st.length_secs = len_s;
                        st.message = match saved_ok {
                            Ok(_) => format!(
                                "Opgenomen: {name} · {} ({hz:.0} Hz) · {len_s:.2}s",
                                midi_note_name(root)
                            ),
                            Err(e) => format!("Opgenomen (niet opgeslagen): {e}"),
                        };
                    }
                    shared_rec
                        .a49
                        .show_oled(0, "STEM KLAAR", format!("Root: {}", midi_note_name(root)));
                    let buf = SampleBuffer {
                        name,
                        path: path_str,
                        left: trimmed_l,
                        right: trimmed_r,
                        sample_rate: host_sr,
                        detected_root: root,
                        detected_hz: hz,
                    };
                    let _ = shared_rec.audio_cmd_tx.try_send(AudioCommand::SwapSample(buf));
                }
            })
            .ok();

        // Seed starter IRs & auto-pick default Windows microphone asynchronously
        let shared_init = Arc::clone(&shared);
        let saved_ir = params.last_ir_path.lock().clone();
        let saved_sf2 = params.last_sf2_path.lock().clone();
        let saved_sample = params.last_sample_path.lock().clone();
        std::thread::spawn(move || {
            if let Some(default_mic) = mic::default_input_device_name() {
                let mut cur = shared_init.selected_mic.lock();
                if cur.is_empty() {
                    *cur = default_mic;
                }
            }
            let ir_dir = dsp::irs_dir();
            let _ = std::fs::create_dir_all(dsp::soundfonts_dir());
            let _ = std::fs::create_dir_all(dsp::profiles_dir());
            let _ = std::fs::create_dir_all(dsp::samples_dir());
            if let Ok(starters) = ensure_starter_irs(&ir_dir) {
                let target_ir = if !saved_ir.is_empty() && PathBuf::from(&saved_ir).exists() {
                    Some(PathBuf::from(saved_ir))
                } else {
                    starters.first().cloned()
                };
                if let Some(p) = target_ir {
                    shared_init.request_load_ir(p);
                }
            }
            if !saved_sf2.is_empty() && PathBuf::from(&saved_sf2).exists() {
                shared_init.request_load_sf2(PathBuf::from(saved_sf2));
            } else {
                let sf2_dir = dsp::soundfonts_dir();
                let preferred = sf2_dir.join("TimGM6mb.sf2");
                let auto_sf2 = if preferred.exists() {
                    Some(preferred)
                } else {
                    std::fs::read_dir(&sf2_dir).ok().and_then(|entries| {
                        let mut paths: Vec<PathBuf> = entries
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| {
                                p.is_file()
                                    && p.extension()
                                        .and_then(|x| x.to_str())
                                        .map(|x| x.eq_ignore_ascii_case("sf2"))
                                        .unwrap_or(false)
                            })
                            .collect();
                        paths.sort();
                        paths.into_iter().next()
                    })
                };
                if let Some(p) = auto_sf2 {
                    shared_init.request_load_sf2(p);
                }
            }
            if !saved_sample.is_empty() && PathBuf::from(&saved_sample).exists() {
                shared_init.request_load_sample(PathBuf::from(saved_sample));
            } else {
                let _ = shared_init
                    .audio_cmd_tx
                    .try_send(AudioCommand::SwapSample(create_default_hum_sample(48_000.0)));
            }
        });

        let sr = 48_000.0;
        let ctrl_smooth = std::array::from_fn(|i| {
            TargetParam::ALL
                .get(i)
                .map(|&t| params.float_param(t).default_plain_value())
                .unwrap_or(0.0)
        });
        let smooth_alpha = 1.0 - (-1.0 / (0.010_f32 * sr)).exp();

        Self {
            params,
            shared,
            piano: KettenPiano::new(sr),
            doom: DoomSynth::new(sr),
            versatile: VersatileSynth::new(sr),
            hard_perc: HardPercEngine::new(sr),
            sampler: VoiceSampler::new(sr),
            sf2: Sf2Engine::new(sr),
            shaper: InstrumentShaper::new(sr),
            drive: DriveEffect::new(sr),
            convolver: PartitionedConvolver::identity(sr),
            chorus: ChorusEffect::new(sr),
            delay: DelayEffect::new(sr),
            reverb: ReverbEffect::new(sr),
            scratch_l: vec![0.0; 1024],
            scratch_r: vec![0.0; 1024],
            ctrl_smooth,
            smooth_alpha,
            sample_rate: sr,
            last_source: SoundSource::Piano,
            test_chord_remaining: 0,
            test_chord_notes: [60, 64, 67, 74],
            test_chord_len: 4,
            test_seq_active: false,
            test_seq_step: 0,
            test_seq_counter: 0,
            test_seq_interval: 19_200,
            test_seq_notes: [36, 42, 38, 40],
            test_seq_len: 4,
            rec_finish_tx,
            peak_decay: 0.9995,
            last_playing: false,
            last_recording: false,
            last_dash_key: (255, 0, 255),
        }
    }
}

impl KettenRack {
    fn drain_a49_events(&self) {
        while let Some(ev) = self.shared.a49.poll_event() {
            match ev {
                A49Event::KnobTurn {
                    slot,
                    shifted,
                    delta,
                } => {
                    let source = ControlSource::A49Knob { slot, shifted };
                    let captured = {
                        let mut cfg = self.shared.mapping.lock();
                        let mut learn = self.shared.learn.lock();
                        let res = learn.try_capture(&mut cfg, source);
                        (res, learn.current_target())
                    };
                    if let (Some(bound_target), next_target) = captured {
                        self.shared.mapping_dirty.store(true, Ordering::Relaxed);
                        if let Some(nt) = next_target {
                            self.shared.a49.set_learn_hold(true);
                            self.shared
                                .a49
                                .show_oled(0, format!("OK->{}", nt.label()), "Volgende knop...");
                        } else {
                            self.shared.a49.set_learn_hold(false);
                            self.shared
                                .a49
                                .show_oled(0, format!("OK: {}", bound_target.label()), source.badge());
                        }
                        continue;
                    }

                    // Normal parameter relative control with capacitive Touch-Guard Deadzone
                    let (mapping, global_step, deadzone) = {
                        let cfg = self.shared.mapping.lock();
                        (
                            cfg.find_for_slot(slot, shifted).cloned(),
                            cfg.encoder_sensitivity,
                            cfg.touch_deadzone,
                        )
                    };
                    if let Some(m) = mapping {
                        let filter_res = self
                            .shared
                            .knob_filter
                            .lock()
                            .filter_turn(slot, shifted, delta, deadzone);
                        let cur = self.shared.bridge.get_normalized(m.target);
                        match filter_res {
                            KnobFilterResult::PeekOnly => {
                                // Show current value on OLED without moving the parameter!
                                let short_val = self.params.format_value_short(m.target, cur);
                                self.shared.a49.show_oled(
                                    slot,
                                    m.target.label(),
                                    a49::format_bar_value(cur, &short_val),
                                );
                            }
                            KnobFilterResult::Move(d) => {
                                let next = m.apply_relative_with_scale(cur, d, global_step);
                                self.shared.bridge.set_from_controller(m.target, next);
                                let short_val = self.params.format_value_short(m.target, next);
                                self.shared.a49.show_oled(
                                    slot,
                                    m.target.label(),
                                    a49::format_bar_value(next, &short_val),
                                );
                            }
                        }
                    }
                }
                A49Event::ButtonPress { id } => {
                    self.shared.trigger_button_action(id);
                }
                A49Event::NavBank { dir } => {
                    self.shared.step_category(dir as isize);
                }
                A49Event::NavPreset { dir } => {
                    let cur_src =
                        SoundSource::from_index(self.shared.desired_source.load(Ordering::Relaxed));
                    let has_sf2 = !self.shared.sf2_status.lock().presets.is_empty();
                    if cur_src == SoundSource::SoundFont && has_sf2 {
                        self.shared.step_sf2_preset(dir as isize);
                    } else {
                        self.shared.step_source(dir as isize);
                    }
                }
                A49Event::OctaveChanged { offset } => {
                    let lbl = if offset > 0 {
                        format!("+{offset}")
                    } else {
                        format!("{offset}")
                    };
                    self.shared.a49.show_oled(0, "OCTAVE", lbl);
                }
                A49Event::EncoderTurn { delta } => {
                    let dir = if delta > 0.0 { 1i8 } else { -1i8 };
                    let (slot_name, is_on, rot_res) = {
                        let mut nav = self.shared.fx_nav.lock();
                        let res = nav.on_rotate(dir);
                        (nav.current_slot().name(), nav.is_current_fx_enabled(), res)
                    };
                    match rot_res {
                        FxRotateAction::FxDisabled => {
                            self.shared.a49.show_oled(
                                0,
                                format!("FX: {slot_name} [UIT]"),
                                "Klik om aan te zetten",
                            );
                        }
                        FxRotateAction::FocusItem(FxNavItem::ToggleBypass) => {
                            self.shared.a49.show_oled(
                                0,
                                format!(
                                    "FX: {slot_name} [{}]",
                                    if is_on { "AAN" } else { "UIT" }
                                ),
                                "Klik=Uit  Draai=param",
                            );
                        }
                        FxRotateAction::FocusItem(FxNavItem::IrFile) => {
                            let ir_name = self.shared.ir_status.lock().loaded_name.clone();
                            self.shared
                                .a49
                                .show_oled(0, format!("IR: {ir_name}"), "Klik = wissel IR");
                        }
                        FxRotateAction::FocusItem(FxNavItem::Param(t)) => {
                            let cur = self.shared.bridge.get_normalized(t);
                            let short_val = self.params.format_value_short(t, cur);
                            self.shared.a49.show_oled(
                                0,
                                format!("{slot_name}: {}", t.label()),
                                a49::format_bar_value(cur, &short_val),
                            );
                        }
                        FxRotateAction::AdjustItem(FxNavItem::IrFile, d) => {
                            self.shared.step_ir(d as isize);
                        }
                        FxRotateAction::AdjustItem(FxNavItem::Param(t), d) => {
                            let cur = self.shared.bridge.get_normalized(t);
                            let next = (cur + d as f32 * 0.04).clamp(0.0, 1.0);
                            self.shared.bridge.set_from_controller(t, next);
                            let short_val = self.params.format_value_short(t, next);
                            self.shared.a49.show_oled(
                                0,
                                format!("* {} *", t.label()),
                                a49::format_bar_value(next, &short_val),
                            );
                        }
                        FxRotateAction::AdjustItem(FxNavItem::ToggleBypass, _) => {}
                    }
                }
                A49Event::EncoderMove { dx, dy } => {
                    let (slot_name, is_on) = {
                        let mut nav = self.shared.fx_nav.lock();
                        if dx != 0 {
                            nav.step_fx(dx as isize);
                        } else if dy != 0 {
                            nav.on_back_or_up();
                        }
                        (nav.current_slot().name(), nav.is_current_fx_enabled())
                    };
                    let l1 = format!("FX: {slot_name} [{}]", if is_on { "AAN" } else { "UIT" });
                    let l2 = if is_on {
                        "Klik=Uit  Draai=param"
                    } else {
                        "Klik = aanzetten"
                    };
                    self.shared.a49.show_oled(0, l1, l2);
                }
            }
        }
    }

    fn handle_midi_cc(&self, channel: u8, cc: u8, value: f32) {
        let source = ControlSource::MidiCc { channel, cc };
        let captured = {
            let mut cfg = self.shared.mapping.lock();
            let mut learn = self.shared.learn.lock();
            let res = learn.try_capture(&mut cfg, source);
            (res, learn.current_target())
        };
        if let (Some(bound), next) = captured {
            self.shared.mapping_dirty.store(true, Ordering::Relaxed);
            if let Some(nt) = next {
                self.shared.a49.set_learn_hold(true);
                self.shared
                    .a49
                    .show_oled(0, format!("OK->{}", nt.label()), "Volgende knop...");
            } else {
                self.shared.a49.set_learn_hold(false);
                self.shared
                    .a49
                    .show_oled(0, format!("OK: {}", bound.label()), source.badge());
            }
            return;
        }

        let target_mapping = {
            let cfg = self.shared.mapping.lock();
            cfg.knob_mappings
                .iter()
                .find(|m| m.source == source)
                .cloned()
        };
        if let Some(m) = target_mapping {
            let next = m.apply_absolute(value);
            self.shared.bridge.set_from_controller(m.target, next);
            let short_val = self.params.format_value_short(m.target, next);
            self.shared.a49.show_oled(
                0,
                m.target.label(),
                a49::format_bar_value(next, &short_val),
            );
        }
    }

    fn compute_block_targets(&self) -> [f32; NUM_TARGET_PARAMS] {
        std::array::from_fn(|i| {
            let Some(&target) = TargetParam::ALL.get(i) else {
                return 0.0;
            };
            let p = self.params.float_param(target);
            if self.shared.bridge.is_controller_active(target) {
                p.preview_plain(self.shared.bridge.get_normalized(target))
            } else {
                let host_norm = p.modulated_normalized_value();
                self.shared
                    .bridge
                    .sync_from_host_if_changed(target, host_norm);
                p.modulated_plain_value()
            }
        })
    }

    fn doom_kind(source: SoundSource) -> Option<DoomInstrumentKind> {
        match source {
            SoundSource::DoomOrgan => Some(DoomInstrumentKind::Organ),
            SoundSource::DoomFuzzBass => Some(DoomInstrumentKind::FuzzBass),
            SoundSource::DoomGuitar => Some(DoomInstrumentKind::Guitar),
            SoundSource::DoomBell => Some(DoomInstrumentKind::Bell),
            SoundSource::DoomStrings => Some(DoomInstrumentKind::Strings),
            _ => None,
        }
    }

    fn versatile_kind(source: SoundSource) -> Option<VersatileKind> {
        match source {
            SoundSource::RhodesEp => Some(VersatileKind::RhodesEp),
            SoundSource::FmKeys => Some(VersatileKind::FmKeys),
            SoundSource::HammondOrgan => Some(VersatileKind::HammondOrgan),
            SoundSource::Harpsichord => Some(VersatileKind::Harpsichord),
            SoundSource::AnalogPoly => Some(VersatileKind::AnalogPoly),
            SoundSource::Acid303 => Some(VersatileKind::Acid303),
            SoundSource::SupersawLead => Some(VersatileKind::SupersawLead),
            SoundSource::AmbientPad => Some(VersatileKind::AmbientPad),
            SoundSource::Chiptune8Bit => Some(VersatileKind::Chiptune8Bit),
            SoundSource::Sub808Bass => Some(VersatileKind::Sub808Bass),
            SoundSource::HarpPluck => Some(VersatileKind::HarpPluck),
            SoundSource::Marimba => Some(VersatileKind::Marimba),
            SoundSource::BrassEnsemble => Some(VersatileKind::BrassEnsemble),
            SoundSource::ChoirPad => Some(VersatileKind::ChoirPad),
            SoundSource::Flute => Some(VersatileKind::Flute),
            _ => None,
        }
    }

    fn hard_mode(source: SoundSource) -> Option<HardMode> {
        match source {
            SoundSource::HardstyleKick => Some(HardMode::HardstyleKick),
            SoundSource::FrenchcoreKick => Some(HardMode::FrenchcoreKick),
            SoundSource::HardPercKit => Some(HardMode::PercKit),
            SoundSource::ClassicDrumKit => Some(HardMode::ClassicKit),
            _ => None,
        }
    }

    fn trigger_source_note_on(&mut self, source: SoundSource, note: u8, velocity: f32) {
        self.shaper.note_on(note, velocity);
        if let Some(kind) = Self::doom_kind(source) {
            self.doom.note_on(kind, note, velocity);
        } else if let Some(kind) = Self::versatile_kind(source) {
            self.versatile.note_on(kind, note, velocity);
        } else if let Some(mode) = Self::hard_mode(source) {
            self.hard_perc.note_on(mode, note, velocity);
        } else if source == SoundSource::VoiceSampler {
            self.sampler.note_on(note, velocity);
        } else if source == SoundSource::SoundFont {
            self.sf2
                .note_on(note, (velocity.clamp(0.0, 1.0) * 127.0) as u8);
            if !self.sf2.is_loaded() {
                self.piano.note_on(note, velocity);
            }
        } else {
            self.piano.note_on(note, velocity);
        }
    }

    fn trigger_source_note_off(&mut self, note: u8) {
        self.shaper.note_off(note);
        self.piano.note_off(note);
        self.doom.note_off(note);
        self.versatile.note_off(note);
        self.sampler.note_off(note);
        self.sf2.note_off(note);
    }

    fn handle_note_event(&mut self, source: SoundSource, event: NoteEvent<()>) {
        match event {
            NoteEvent::NoteOn { note, velocity, .. } => {
                self.trigger_source_note_on(source, note, velocity);
                if source == SoundSource::HardPercKit {
                    let drum = kit_drum_name(note);
                    if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                        *info = format!("{drum} (N{note})");
                    }
                    self.shared.a49.show_oled(0, "HARD/FC KIT", drum);
                } else if source == SoundSource::ClassicDrumKit {
                    let drum = classic_kit_drum_name(note);
                    if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                        *info = format!("{drum} (N{note})");
                    }
                    self.shared.a49.show_oled(0, "808/909 KIT", drum);
                } else if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                    *info = format!("Note {} (vel {:.0}%)", note, velocity * 100.0);
                }
            }
            NoteEvent::NoteOff { note, .. } => {
                self.trigger_source_note_off(note);
            }
            NoteEvent::MidiCC {
                channel, cc, value, ..
            } => {
                // Sustain pedal (CC 64) & Mod wheel (CC 1) always work musically
                if cc == 64 {
                    let on = value >= 0.5;
                    self.piano.set_sustain(on);
                    self.doom.set_sustain(on);
                    self.versatile.set_sustain(on);
                    self.sampler.set_sustain(on);
                    self.sf2.control_change(64, (value * 127.0) as u8);
                } else if cc == 1 {
                    self.piano.set_mod_wheel(value);
                    self.doom.set_mod_wheel(value);
                    self.versatile.set_mod_wheel(value);
                    self.sf2.control_change(1, (value * 127.0) as u8);
                } else {
                    self.sf2.control_change(cc, (value * 127.0) as u8);
                    self.handle_midi_cc(channel, cc, value);
                }
            }
            NoteEvent::MidiPitchBend { value, .. } => {
                // nih-plug normalized 0.0..1.0 -> -1.0..1.0
                let centered = (value - 0.5) * 2.0;
                self.piano.set_pitch_bend(centered);
                self.doom.set_pitch_bend(centered);
                self.versatile.set_pitch_bend(centered);
                self.hard_perc.set_pitch_bend(centered);
                self.sampler.set_pitch_bend(centered);
                self.sf2.pitch_bend(centered);
            }
            _ => {}
        }
    }
}

impl Plugin for KettenRack {
    const NAME: &'static str = "KettenRack";
    const VENDOR: &'static str = "Ketten";
    const URL: &'static str = "https://ketten.nl";
    const EMAIL: &'static str = "info@ketten.nl";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: None,
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
    ];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        let params = Arc::clone(&self.params);
        let shared = Arc::clone(&self.shared);
        create_egui_editor(
            self.params.editor_state.clone(),
            gui::GuiState::default(),
            |ctx, state| gui::build_gui(ctx, state),
            move |ctx, setter, state| gui::update_gui(ctx, setter, &params, &shared, state),
        )
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        let sr = buffer_config.sample_rate;
        self.sample_rate = sr;
        self.smooth_alpha = 1.0 - (-1.0 / (0.010_f32 * sr.max(8000.0))).exp();
        for (i, &t) in TargetParam::ALL.iter().enumerate() {
            let p = self.params.float_param(t);
            self.ctrl_smooth[i] = p.modulated_plain_value();
            self.shared
                .bridge
                .record_host_sync(t, p.modulated_normalized_value());
        }
        self.shared.sample_rate.store(sr, Ordering::Relaxed);
        self.piano.set_sample_rate(sr);
        self.doom.set_sample_rate(sr);
        self.versatile.set_sample_rate(sr);
        self.hard_perc.set_sample_rate(sr);
        self.sampler.set_sample_rate(sr);
        self.sf2.set_sample_rate(sr);
        self.shaper.set_sample_rate(sr);
        self.drive.set_sample_rate(sr);
        self.chorus.set_sample_rate(sr);
        self.delay.set_sample_rate(sr);
        self.reverb.set_sample_rate(sr);
        let max_bs = (buffer_config.max_buffer_size as usize).max(256);
        self.scratch_l.resize(max_bs, 0.0);
        self.scratch_r.resize(max_bs, 0.0);
        self.sf2.ensure_scratch(max_bs);
        self.peak_decay = 0.25_f32.powf((sr * 0.18).recip());
        true
    }

    fn reset(&mut self) {
        self.piano.reset();
        self.doom.reset();
        self.versatile.reset();
        self.hard_perc.reset();
        self.sampler.reset();
        self.sf2.reset();
        self.shaper.reset();
        self.drive.reset();
        self.convolver.reset();
        self.chorus.reset();
        self.delay.reset();
        self.reverb.reset();
        self.test_chord_remaining = 0;
        self.test_seq_active = false;
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        // 1. Sync transport state to A49 PLAY / REC LEDs
        let transport = context.transport();
        let playing = transport.playing;
        let recording = transport.recording;
        if playing != self.last_playing {
            self.last_playing = playing;
            self.shared.a49.set_led(a49::BTN_PLAY, playing);
        }
        if recording != self.last_recording {
            self.last_recording = recording;
            self.shared.a49.set_led(a49::BTN_REC, recording);
        }
        if let Some(mut ls) = self.shared.loop_station.try_lock() {
            ls.live_playing = playing;
            ls.live_recording = recording;
            if let Some(sec) = transport.pos_seconds() {
                ls.live_pos_sec = sec;
            }
            ls.live_reaper_loop_active = transport.loop_range_seconds().is_some();
        }

        let source = self.shared.effective_source(self.params.source.value());
        if source != self.last_source {
            self.piano.all_notes_off();
            self.doom.all_notes_off();
            self.versatile.all_notes_off();
            self.sampler.all_notes_off();
            self.sf2.reset();
            self.shaper.all_notes_off();
            self.test_chord_remaining = 0;
            self.test_seq_active = false;
            self.last_source = source;
        }

        // Sync sampler root note & loop toggle once per block
        self.sampler
            .set_root_note(self.shared.sampler_root_note.load(Ordering::Relaxed));
        self.sampler
            .set_loop_enabled(self.shared.sampler_loop.load(Ordering::Relaxed));

        // Update idle OLED dashboard only when BPM, instrument, or FX state changes
        let bpm = transport
            .tempo
            .map(|t| t.round().clamp(0.0, 999.0) as u16)
            .unwrap_or(0);
        let d_on = !self.params.drive_bypass.value();
        let i_on = !self.params.ir_bypass.value();
        let c_on = !self.params.chorus_bypass.value();
        let l_on = !self.params.delay_bypass.value();
        let r_on = !self.params.reverb_bypass.value();
        let fx_mask = (d_on as u8)
            | ((i_on as u8) << 1)
            | ((c_on as u8) << 2)
            | ((l_on as u8) << 3)
            | ((r_on as u8) << 4);
        let dash_key = (source.to_index(), bpm, fx_mask);
        if dash_key != self.last_dash_key {
            if fx_mask != self.last_dash_key.2 {
                if let Some(mut nav) = self.shared.fx_nav.try_lock() {
                    nav.fx_enabled_mask = fx_mask;
                }
            }
            self.last_dash_key = dash_key;
            let (dl1, dl2) = format_dashboard_lines(source, bpm, fx_mask);
            self.shared.a49.update_dashboard(dl1, dl2);
        }

        // 2. Drain background audio commands (IR / SF2 hot-swap, smart test trigger, zero blocking)
        while let Ok(cmd) = self.shared.audio_cmd_rx.try_recv() {
            match cmd {
                AudioCommand::SwapConvolver(conv) => {
                    self.convolver = conv;
                }
                AudioCommand::SwapSf2(loaded) => {
                    let (b, p) = loaded
                        .presets
                        .first()
                        .map(|x| (x.bank, x.program))
                        .unwrap_or((0, 0));
                    self.sf2.swap_synth(loaded.synthesizer, b, p);
                }
                AudioCommand::SelectSf2Preset { bank, program } => {
                    self.sf2.select_preset(bank, program);
                }
                AudioCommand::SwapSample(buf) => {
                    self.sampler.swap_sample(buf);
                }
                AudioCommand::StartSampleRec => {
                    self.sampler.start_recording();
                }
                AudioCommand::StopSampleRec => {
                    if let Some(take) = self.sampler.take_recorded_take() {
                        let _ = self.rec_finish_tx.try_send(take);
                    }
                    self.shared.sampler_recording.store(false, Ordering::Relaxed);
                }
                AudioCommand::ToggleBypass(_) => {}
                AudioCommand::PlayTestChord => {
                    self.test_chord_remaining = 0;
                    self.test_seq_active = false;
                    match source {
                        SoundSource::VoiceSampler => {
                            let root = self.shared.sampler_root_note.load(Ordering::Relaxed);
                            self.test_seq_active = true;
                            self.test_seq_step = 0;
                            self.test_seq_counter = 0;
                            self.test_seq_interval = (self.sample_rate * 0.55) as usize;
                            // Root (C) -> 3 semitones lower (A) -> 4 semitones higher (E)
                            self.test_seq_notes =
                                [root, root.saturating_sub(3), root.saturating_add(4), 0];
                            self.test_seq_len = 3;
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = format!(
                                    "Test: {} -> {} -> {}",
                                    midi_note_name(root),
                                    midi_note_name(root.saturating_sub(3)),
                                    midi_note_name(root.saturating_add(4))
                                );
                            }
                        }
                        SoundSource::HardstyleKick => {
                            self.test_seq_active = true;
                            self.test_seq_step = 0;
                            self.test_seq_counter = 0;
                            // ~150 BPM quarter notes
                            self.test_seq_interval = (self.sample_rate * 0.40) as usize;
                            self.test_seq_notes = [40, 40, 43, 38];
                            self.test_seq_len = 4;
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test: Hardstyle 150 BPM".to_string();
                            }
                        }
                        SoundSource::FrenchcoreKick => {
                            self.test_seq_active = true;
                            self.test_seq_step = 0;
                            self.test_seq_counter = 0;
                            // ~200 BPM quarter notes
                            self.test_seq_interval = (self.sample_rate * 0.30) as usize;
                            self.test_seq_notes = [45, 45, 48, 43];
                            self.test_seq_len = 4;
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test: Frenchcore 200 BPM".to_string();
                            }
                        }
                        SoundSource::HardPercKit => {
                            self.test_seq_active = true;
                            self.test_seq_step = 0;
                            self.test_seq_counter = 0;
                            self.test_seq_interval = (self.sample_rate * 0.24) as usize;
                            // HS Kick -> 909 Hat -> Hard Snare -> FC Kick
                            self.test_seq_notes = [36, 42, 38, 40];
                            self.test_seq_len = 4;
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test: Hard/FC Kit demo".to_string();
                            }
                        }
                        SoundSource::ClassicDrumKit => {
                            self.test_seq_active = true;
                            self.test_seq_step = 0;
                            self.test_seq_counter = 0;
                            self.test_seq_interval = (self.sample_rate * 0.24) as usize;
                            // 808 Kick -> 909 Hat -> 808 Snare -> 808 Cowbell
                            self.test_seq_notes = [36, 42, 38, 47];
                            self.test_seq_len = 4;
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test: 808/909 Drum demo".to_string();
                            }
                        }
                        SoundSource::Acid303 | SoundSource::Sub808Bass => {
                            self.test_seq_active = true;
                            self.test_seq_step = 0;
                            self.test_seq_counter = 0;
                            self.test_seq_interval = (self.sample_rate * 0.24) as usize;
                            self.test_seq_notes = [36, 36, 39, 43];
                            self.test_seq_len = 4;
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = format!("Test: {} bass", source.display_name());
                            }
                        }
                        SoundSource::Flute | SoundSource::Marimba | SoundSource::HarpPluck => {
                            self.test_seq_active = true;
                            self.test_seq_step = 0;
                            self.test_seq_counter = 0;
                            self.test_seq_interval = (self.sample_rate * 0.28) as usize;
                            self.test_seq_notes = [60, 64, 67, 72];
                            self.test_seq_len = 4;
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = format!("Test: {} arpeggio", source.display_name());
                            }
                        }
                        SoundSource::RhodesEp
                        | SoundSource::FmKeys
                        | SoundSource::HammondOrgan
                        | SoundSource::Harpsichord
                        | SoundSource::AnalogPoly
                        | SoundSource::SupersawLead
                        | SoundSource::AmbientPad
                        | SoundSource::Chiptune8Bit
                        | SoundSource::BrassEnsemble
                        | SoundSource::ChoirPad => {
                            let notes = [57, 60, 64, 67]; // Am7
                            self.test_chord_notes = notes;
                            self.test_chord_len = 4;
                            self.test_chord_remaining = (self.sample_rate * 1.25) as usize;
                            for note in notes {
                                self.trigger_source_note_on(source, note, 0.80);
                            }
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = format!("Test: {} (Am7)", source.display_name());
                            }
                        }
                        SoundSource::DoomOrgan | SoundSource::DoomStrings => {
                            let notes = [38, 45, 50, 53]; // Dark Drop-D minor
                            self.test_chord_notes = notes;
                            self.test_chord_len = 4;
                            self.test_chord_remaining = (self.sample_rate * 1.4) as usize;
                            for note in notes {
                                self.trigger_source_note_on(source, note, 0.85);
                            }
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test: Doom D-mineur".to_string();
                            }
                        }
                        SoundSource::DoomFuzzBass | SoundSource::DoomGuitar => {
                            let notes = [38, 45]; // Heavy Drop-D fifth
                            self.test_chord_notes = [38, 45, 0, 0];
                            self.test_chord_len = 2;
                            self.test_chord_remaining = (self.sample_rate * 1.4) as usize;
                            for note in notes {
                                self.trigger_source_note_on(source, note, 0.92);
                            }
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test: Drop-D Riff (D+A)".to_string();
                            }
                        }
                        SoundSource::DoomBell => {
                            let notes = [38, 50]; // Haunting church bell
                            self.test_chord_notes = [38, 50, 0, 0];
                            self.test_chord_len = 2;
                            self.test_chord_remaining = (self.sample_rate * 1.8) as usize;
                            for note in notes {
                                self.trigger_source_note_on(source, note, 0.90);
                            }
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test: Doom Kerkklok".to_string();
                            }
                        }
                        _ => {
                            let notes = [60, 64, 67, 74]; // Cmaj9
                            self.test_chord_notes = notes;
                            self.test_chord_len = 4;
                            self.test_chord_remaining = (self.sample_rate * 1.1) as usize;
                            for note in notes {
                                self.trigger_source_note_on(source, note, 0.78);
                            }
                            if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                                *info = "Test akkoord (Cmaj9)".to_string();
                            }
                        }
                    }
                }
            }
        }

        // 3. Drain incoming A49 hardware events (knobs, buttons, 4D encoder)
        self.drain_a49_events();

        // 4. Compute parameter targets once per block (zero host-read race per sample!)
        let block_targets = self.compute_block_targets();
        let num_samples = buffer.samples();
        if source == SoundSource::SoundFont && self.scratch_l.len() >= num_samples {
            self.sf2.render_block(
                &mut self.scratch_l[..num_samples],
                &mut self.scratch_r[..num_samples],
                1.0,
            );
        }

        let drive_on = !self.params.drive_bypass.value();
        let ir_on = !self.params.ir_bypass.value();
        let chorus_on = !self.params.chorus_bypass.value();
        let delay_on = !self.params.delay_bypass.value();
        let reverb_on = !self.params.reverb_bypass.value();

        let mut next_event = context.next_event();
        let editor_open = self.params.editor_state.is_open();
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;
        let mut in_peak = 0.0_f32;

        for (i, mut channel_samples) in buffer.iter_samples().enumerate() {
            // Sample-accurate MIDI dispatch
            while let Some(event) = next_event {
                if event.timing() as usize > i {
                    break;
                }
                self.handle_note_event(source, event);
                next_event = context.next_event();
            }

            // Advance built-in rhythmic kick/percussion/sampler demo sequence
            if self.test_seq_active {
                if self.test_seq_counter == 0 {
                    if source == SoundSource::VoiceSampler && self.test_seq_step > 0 {
                        let prev_note = self.test_seq_notes[self.test_seq_step - 1];
                        self.trigger_source_note_off(prev_note);
                    } else if matches!(
                        source,
                        SoundSource::Acid303
                            | SoundSource::Sub808Bass
                            | SoundSource::Flute
                            | SoundSource::Marimba
                            | SoundSource::HarpPluck
                    ) && self.test_seq_step > 0
                    {
                        let prev_note = self.test_seq_notes[self.test_seq_step - 1];
                        self.trigger_source_note_off(prev_note);
                    }
                    let note = self.test_seq_notes[self.test_seq_step];
                    self.trigger_source_note_on(source, note, 0.95);
                    if source == SoundSource::HardPercKit {
                        let drum = kit_drum_name(note);
                        if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                            *info = format!("Demo: {drum} (N{note})");
                        }
                    } else if source == SoundSource::ClassicDrumKit {
                        let drum = classic_kit_drum_name(note);
                        if let Some(mut info) = self.shared.last_midi_info.try_lock() {
                            *info = format!("Demo: {drum} (N{note})");
                        }
                    }
                    self.test_seq_step += 1;
                    if self.test_seq_step >= self.test_seq_len {
                        self.test_seq_active = false;
                        if matches!(
                            source,
                            SoundSource::VoiceSampler
                                | SoundSource::Acid303
                                | SoundSource::Sub808Bass
                                | SoundSource::Flute
                                | SoundSource::Marimba
                                | SoundSource::HarpPluck
                        ) {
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

            // Advance built-in test chord release timer
            if self.test_chord_remaining > 0 {
                self.test_chord_remaining -= 1;
                if self.test_chord_remaining == 0 {
                    let notes = self.test_chord_notes;
                    let nlen = self.test_chord_len;
                    for &note in &notes[..nlen] {
                        self.trigger_source_note_off(note);
                    }
                }
            }

            // Smooth every parameter gently toward block target (~10ms 1-pole)
            let a = self.smooth_alpha;
            for idx in 0..self.ctrl_smooth.len() {
                self.ctrl_smooth[idx] += a * (block_targets[idx] - self.ctrl_smooth[idx]);
            }
            let p_bright = self.ctrl_smooth[TargetParam::PianoBrightness.index()];
            let p_hammer = self.ctrl_smooth[TargetParam::PianoHammer.index()];
            let p_release = self.ctrl_smooth[TargetParam::PianoRelease.index()];
            let p_level = self.ctrl_smooth[TargetParam::PianoLevel.index()];
            let drv_amt = self.ctrl_smooth[TargetParam::DriveAmount.index()];
            let drv_tone = self.ctrl_smooth[TargetParam::DriveTone.index()];
            let ir_mix = self.ctrl_smooth[TargetParam::IrMix.index()];
            let ir_lc = self.ctrl_smooth[TargetParam::IrLowCut.index()];
            let ir_hc = self.ctrl_smooth[TargetParam::IrHighCut.index()];
            let ch_rate = self.ctrl_smooth[TargetParam::ChorusRate.index()];
            let ch_depth = self.ctrl_smooth[TargetParam::ChorusDepth.index()];
            let ch_mix = self.ctrl_smooth[TargetParam::ChorusMix.index()];
            let dl_time = self.ctrl_smooth[TargetParam::DelayTime.index()];
            let dl_fb = self.ctrl_smooth[TargetParam::DelayFeedback.index()];
            let dl_mix = self.ctrl_smooth[TargetParam::DelayMix.index()];
            let rv_size = self.ctrl_smooth[TargetParam::ReverbSize.index()];
            let rv_damp = self.ctrl_smooth[TargetParam::ReverbDamping.index()];
            let rv_mix = self.ctrl_smooth[TargetParam::ReverbMix.index()];
            let master = self.ctrl_smooth[TargetParam::MasterGain.index()];
            let shaper_params = ShaperParams {
                attack_sec: self.ctrl_smooth[TargetParam::InstAttack.index()],
                cutoff_hz: self.ctrl_smooth[TargetParam::InstFilterCutoff.index()],
                resonance: self.ctrl_smooth[TargetParam::InstFilterReso.index()],
                bass_db: self.ctrl_smooth[TargetParam::InstBass.index()],
                air_db: self.ctrl_smooth[TargetParam::InstAir.index()],
                vibrato: self.ctrl_smooth[TargetParam::InstVibrato.index()],
                tremolo: self.ctrl_smooth[TargetParam::InstTremolo.index()],
                mod_rate_hz: self.ctrl_smooth[TargetParam::InstModRate.index()],
                width: self.ctrl_smooth[TargetParam::InstWidth.index()],
                sub_level: self.ctrl_smooth[TargetParam::InstSub.index()],
                crush: self.ctrl_smooth[TargetParam::InstCrush.index()],
            };

            let in_l = *channel_samples.get_mut(0).unwrap_or(&mut 0.0);
            let in_r = *channel_samples.get_mut(1).unwrap_or(&mut 0.0);
            in_peak = in_peak.max(in_l.abs()).max(in_r.abs());

            if self.sampler.is_recording() {
                if self.sampler.feed_recording(in_l, in_r) {
                    if let Some(take) = self.sampler.take_recorded_take() {
                        let _ = self.rec_finish_tx.try_send(take);
                    }
                    self.shared.sampler_recording.store(false, Ordering::Relaxed);
                }
            }

            let (mut l, mut r) = match source {
                SoundSource::Piano => {
                    self.piano
                        .process_sample(p_bright, p_hammer, p_release, p_level)
                }
                SoundSource::SoundFont => {
                    if self.sf2.is_loaded() && i < self.scratch_l.len() {
                        (self.scratch_l[i] * p_level, self.scratch_r[i] * p_level)
                    } else {
                        self.piano
                            .process_sample(p_bright, p_hammer, p_release, p_level)
                    }
                }
                SoundSource::VoiceSampler => {
                    self.sampler
                        .process_sample(p_bright, p_hammer, p_release, p_level)
                }
                SoundSource::DoomOrgan
                | SoundSource::DoomFuzzBass
                | SoundSource::DoomGuitar
                | SoundSource::DoomBell
                | SoundSource::DoomStrings => {
                    self.doom
                        .process_sample(p_bright, p_hammer, p_release, p_level)
                }
                SoundSource::RhodesEp
                | SoundSource::FmKeys
                | SoundSource::HammondOrgan
                | SoundSource::Harpsichord
                | SoundSource::AnalogPoly
                | SoundSource::Acid303
                | SoundSource::SupersawLead
                | SoundSource::AmbientPad
                | SoundSource::Chiptune8Bit
                | SoundSource::Sub808Bass
                | SoundSource::HarpPluck
                | SoundSource::Marimba
                | SoundSource::BrassEnsemble
                | SoundSource::ChoirPad
                | SoundSource::Flute => {
                    self.versatile
                        .process_sample(p_bright, p_hammer, p_release, p_level)
                }
                SoundSource::HardstyleKick
                | SoundSource::FrenchcoreKick
                | SoundSource::HardPercKit
                | SoundSource::ClassicDrumKit => {
                    self.hard_perc
                        .process_sample(p_bright, p_hammer, p_release, p_level)
                }
                SoundSource::AudioIn => (in_l, in_r),
            };

            (l, r) = self.shaper.process_sample(l, r, &shaper_params);

            if drive_on {
                (l, r) = self.drive.process_sample(l, r, drv_amt, drv_tone);
            }
            if ir_on {
                (l, r) = self.convolver.process_sample(l, r, ir_mix, ir_lc, ir_hc);
            }
            if chorus_on && ch_mix > 0.001 {
                (l, r) = self.chorus.process_sample(l, r, ch_rate, ch_depth, ch_mix);
            }
            if delay_on && dl_mix > 0.001 {
                (l, r) = self.delay.process_sample(l, r, dl_time, dl_fb, dl_mix);
            }
            if reverb_on && rv_mix > 0.001 {
                (l, r) = self.reverb.process_sample(l, r, rv_size, rv_damp, rv_mix);
            }

            // Master gain + musical soft limiter
            l = (l * master).tanh();
            r = (r * master).tanh();

            if editor_open {
                self.shared.scope.push(0.5 * (l + r));
            }

            if let Some(s) = channel_samples.get_mut(0) {
                *s = l;
            }
            if let Some(s) = channel_samples.get_mut(1) {
                *s = r;
            }

            peak_l = peak_l.max(l.abs());
            peak_r = peak_r.max(r.abs());
        }

        // Flush any remaining events whose timing exceeded buffer length
        while let Some(event) = next_event {
            self.handle_note_event(source, event);
            next_event = context.next_event();
        }

        let total_voices = self.piano.active_voice_count()
            + self.doom.active_voice_count()
            + self.versatile.active_voice_count()
            + self.hard_perc.active_voice_count()
            + self.sampler.active_voice_count();
        self.shared
            .active_voices
            .store(total_voices as u32, Ordering::Relaxed);
        if self.sampler.is_recording() {
            self.shared
                .sampler_rec_secs
                .store(self.sampler.recording_seconds(), Ordering::Relaxed);
        } else if self.shared.sampler_recording.load(Ordering::Relaxed) {
            self.shared.sampler_rec_secs.store(
                self.shared.mic_live_secs.load(Ordering::Relaxed),
                Ordering::Relaxed,
            );
        }
        // Only decay `input_peak` from REAPER Track In when no direct Windows mic recorder is active
        if self.shared.selected_mic.lock().is_empty()
            || !self.shared.sampler_recording.load(Ordering::Relaxed)
        {
            let prev_in = self.shared.input_peak.load(Ordering::Relaxed);
            let next_in = if in_peak > prev_in {
                in_peak
            } else {
                prev_in * self.peak_decay
            };
            self.shared
                .input_peak
                .store(next_in.min(1.0), Ordering::Relaxed);
        }

        if self.params.editor_state.is_open() {
            let cur_l = self.shared.peak_l.load(Ordering::Relaxed);
            let cur_r = self.shared.peak_r.load(Ordering::Relaxed);
            let nl = if peak_l > cur_l {
                peak_l
            } else {
                cur_l * self.peak_decay
            };
            let nr = if peak_r > cur_r {
                peak_r
            } else {
                cur_r * self.peak_decay
            };
            self.shared.peak_l.store(nl.min(1.0), Ordering::Relaxed);
            self.shared.peak_r.store(nr.min(1.0), Ordering::Relaxed);
        }

        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for KettenRack {
    const CLAP_ID: &'static str = "nl.ketten.ketten-rack";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("KettenRack — Expressive Piano, SF2, GP-5 IR Convolver & Komplete Kontrol A49 NIHIA");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for KettenRack {
    const VST3_CLASS_ID: [u8; 16] = *b"KettenRackVST3v1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Fx,
    ];
}

pub fn format_dashboard_lines(source: SoundSource, bpm: u16, fx_mask: u8) -> (String, String) {
    let line1 = "KETTEN".to_string();
    let d = if (fx_mask & 1) != 0 { 'D' } else { '.' };
    let i = if (fx_mask & 2) != 0 { 'I' } else { '.' };
    let c = if (fx_mask & 4) != 0 { 'C' } else { '.' };
    let l = if (fx_mask & 8) != 0 { 'L' } else { '.' };
    let r = if (fx_mask & 16) != 0 { 'R' } else { '.' };
    let line2 = if bpm > 0 {
        format!("{bpm} BPM - {}", source.dash_short())
    } else {
        format!("{:<7} [{d}{i}{c}{l}{r}]", source.dash_short())
    };
    (line1, line2)
}

nih_export_clap!(KettenRack);
nih_export_vst3!(KettenRack);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_lines_fit_a49_oled_width() {
        for &src in SoundSource::ALL {
            let (l1, l2) = format_dashboard_lines(src, 150, 0b10011);
            assert_eq!(l1, "KETTEN");
            assert!(l2.contains("150 BPM"), "line2 missing BPM: {l2}");
            assert!(l1.len() <= 20 && l1.is_ascii(), "line1 too long: {l1}");
            assert!(l2.len() <= 20 && l2.is_ascii(), "line2 too long: {l2}");
        }
        let (l1_no_bpm, l2_no_bpm) = format_dashboard_lines(SoundSource::Piano, 0, 0b10011);
        assert_eq!(l1_no_bpm, "KETTEN");
        assert!(l2_no_bpm.contains("[DI..R]"));
    }

    #[test]
    fn fx_nav_4d_encoder_browse_toggle_and_edit_flow() {
        let mut nav = FxNavState::default();
        assert_eq!(nav.current_slot(), FxSlot::Drive);
        assert!(!nav.is_current_fx_enabled());

        // Rotating while FX is disabled returns FxDisabled
        assert_eq!(nav.on_rotate(1), FxRotateAction::FxDisabled);

        // Clicking item 0 enables Drive
        assert_eq!(
            nav.on_click(),
            FxClickAction::ToggleBypass(TargetAction::ToggleDriveBypass, true)
        );
        assert!(nav.is_current_fx_enabled());

        // Rotating scrolls into DriveAmount, then DriveTone
        assert_eq!(
            nav.on_rotate(1),
            FxRotateAction::FocusItem(FxNavItem::Param(TargetParam::DriveAmount))
        );
        assert_eq!(nav.focused_param(), Some(TargetParam::DriveAmount));

        // Click enters edit mode; rotate adjusts DriveAmount; click exits edit mode
        assert_eq!(
            nav.on_click(),
            FxClickAction::SetEditing(FxNavItem::Param(TargetParam::DriveAmount), true)
        );
        assert_eq!(
            nav.on_rotate(1),
            FxRotateAction::AdjustItem(FxNavItem::Param(TargetParam::DriveAmount), 1)
        );
        assert_eq!(
            nav.on_click(),
            FxClickAction::SetEditing(FxNavItem::Param(TargetParam::DriveAmount), false)
        );

        // Step right moves to GP-5 IR and resets to item 0
        nav.step_fx(1);
        assert_eq!(nav.current_slot(), FxSlot::Ir);
        assert_eq!(nav.selected_item, 0);
        assert!(!nav.editing);
    }

    #[test]
    fn scope_buffer_preserves_chronological_order() {
        let scope = ScopeBuffer::new();
        for i in 0..(SCOPE_LEN + 123) {
            scope.push(i as f32);
        }
        let mut out = [0.0_f32; SCOPE_LEN];
        scope.read_ordered(&mut out);
        assert_eq!(out[0], 123.0);
        assert_eq!(out[SCOPE_LEN - 1], (SCOPE_LEN + 122) as f32);
    }

    #[test]
    fn ketten_rack_default_piano_outputs_audio_on_note_on() {
        let params = KettenParams::default();
        for &t in TargetParam::ALL {
            let p = params.float_param(t);
            p.smoothed.reset(p.modulated_plain_value());
        }
        let mut piano = KettenPiano::new(48_000.0);
        piano.note_on(60, 0.85);

        let bright = params.float_param(TargetParam::PianoBrightness).modulated_plain_value();
        let hammer = params.float_param(TargetParam::PianoHammer).modulated_plain_value();
        let release = params.float_param(TargetParam::PianoRelease).modulated_plain_value();
        let level = params.float_param(TargetParam::PianoLevel).modulated_plain_value();
        let master = params.float_param(TargetParam::MasterGain).modulated_plain_value();

        let mut peak = 0.0_f32;
        for _ in 0..2048 {
            let (l, r) = piano.process_sample(bright, hammer, release, level);
            peak = peak.max((l * master).tanh().abs()).max((r * master).tanh().abs());
        }
        assert!(peak > 0.05, "Expected audible default KettenRack output, got peak {peak}");
    }

    #[test]
    fn bundled_timgm6mb_soundfont_loads_over_100_presets() {
        let p = dsp::soundfonts_dir().join("TimGM6mb.sf2");
        if p.exists() {
            let loaded = load_soundfont(&p, 48_000.0).expect("TimGM6mb.sf2 should load cleanly");
            assert!(
                loaded.presets.len() >= 100,
                "Expected >= 100 GM presets, got {}",
                loaded.presets.len()
            );
        }
    }

    #[test]
    fn loop_station_full_record_play_overdub_lifecycle() {
        let mut ls = LoopStationState::default();
        assert_eq!(ls.status_badge(), None);

        // 1. Toggle Loop ON
        let (l1, _, cmds) = ls.toggle_loop();
        assert!(ls.loop_enabled);
        assert_eq!(l1, "LOOP AAN");
        assert_eq!(ls.status_badge(), Some("LOOP: KLAAR"));
        assert!(cmds.iter().any(|(a, _)| a == "/action/40503"));
        assert!(cmds.iter().any(|(a, _)| a == "/repeat"));

        // 2. First REC starts initial loop recording at 4.0s
        ls.live_pos_sec = 4.0;
        let (l1, _, cmds) = ls.press_record();
        assert_eq!(l1, "LOOP OPNAME");
        assert!(ls.initial_recording);
        assert_eq!(ls.loop_start_sec, Some(4.0));
        assert_eq!(ls.status_badge(), Some("LOOP: OPNAME"));
        assert!(cmds.iter().any(|(a, _)| a == "/record"));

        // 3. Second REC closes loop at 12.0s, jumps to start & plays
        ls.live_recording = true;
        ls.live_pos_sec = 12.0;
        let (l1, _, cmds) = ls.press_record();
        assert_eq!(l1, "LOOP SPEELT");
        assert!(!ls.initial_recording);
        assert_eq!(ls.loop_end_sec, Some(12.0));
        assert_eq!(ls.status_badge(), Some("LOOP: SPEELT"));
        assert_eq!(cmds.len(), 5);
        assert_eq!(cmds[0], ("/loop/start/time".to_string(), Some(4.0)));
        assert_eq!(cmds[1], ("/loop/end/time".to_string(), Some(12.0)));
        assert_eq!(cmds[2], ("/record".to_string(), Some(1.0)));
        assert_eq!(cmds[3], ("/time".to_string(), Some(4.0)));
        assert_eq!(cmds[4], ("/play".to_string(), Some(1.0)));

        // 4. Third REC punches INTO overdub over the active loop
        ls.live_recording = false;
        let (l1, _, cmds) = ls.press_record();
        assert_eq!(l1, "OVERDUB AAN");
        assert!(cmds.iter().any(|(a, _)| a == "/action/40503"));
        assert!(cmds.iter().any(|(a, _)| a == "/record"));

        // 5. Fourth REC punches OUT of overdub while loop continues
        ls.live_recording = true;
        let (l1, _, cmds) = ls.press_record();
        assert_eq!(l1, "LOOP SPEELT");
        assert_eq!(cmds, vec![("/record".to_string(), Some(1.0))]);

        // 6. Toggle Loop OFF resets cleanly
        let (l1, _, cmds) = ls.toggle_loop();
        assert!(!ls.loop_enabled);
        assert_eq!(l1, "LOOP UIT");
        assert_eq!(ls.status_badge(), None);
        assert!(cmds.iter().any(|(a, _)| a == "/repeat"));
    }
}
