pub mod theme;
pub mod widgets;

use crate::a49;
use crate::dsp;
use crate::mapping::{LearnState, MappingConfig, TargetAction, TargetParam};
use crate::params::{KettenParams, SoundSource, SourceCategory};
use crate::{FxNavItem, SharedState};
use nih_plug::prelude::{Param, ParamSetter};
use nih_plug_egui::egui::{self, Color32, CornerRadius, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::Arc;

pub struct GuiState {
    pub available_irs: Vec<PathBuf>,
    pub available_sf2s: Vec<PathBuf>,
    pub available_samples: Vec<PathBuf>,
    pub available_profiles: Vec<PathBuf>,
    pub available_mics: Vec<String>,
    pub osc_addr_edit: String,
    pub status_toast: String,
    pub visualizer: widgets::VisualizerState,
    pub initialized: bool,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            available_irs: Vec::new(),
            available_sf2s: Vec::new(),
            available_samples: Vec::new(),
            available_profiles: Vec::new(),
            available_mics: Vec::new(),
            osc_addr_edit: "127.0.0.1:8000".to_string(),
            status_toast: String::new(),
            visualizer: widgets::VisualizerState::default(),
            initialized: false,
        }
    }
}

impl GuiState {
    pub fn scan_assets(&mut self) {
        self.available_irs = scan_ext(&dsp::irs_dir(), "wav");
        self.available_sf2s = scan_ext(&dsp::soundfonts_dir(), "sf2");
        self.available_samples = scan_ext(&dsp::samples_dir(), "wav");
        self.available_profiles = scan_ext(&dsp::profiles_dir(), "json");
        self.available_mics = dsp::mic::list_input_devices();
    }
}

fn scan_ext(dir: &PathBuf, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file()
                && p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x.eq_ignore_ascii_case(ext))
                    .unwrap_or(false)
            {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

pub fn build_gui(ctx: &egui::Context, _state: &mut GuiState) {
    theme::apply_ketten_theme(ctx);
}

pub fn update_gui(
    ctx: &egui::Context,
    setter: &ParamSetter,
    params: &Arc<KettenParams>,
    shared: &Arc<SharedState>,
    ui_state: &mut GuiState,
) {
    if !ui_state.initialized {
        ui_state.scan_assets();
        ui_state.osc_addr_edit = shared.mapping.lock().osc_target.clone();
        ui_state.initialized = true;
    }

    // Drain any direct Windows mic capture errors
    while let Ok(err) = shared.mic_err_rx.try_recv() {
        shared
            .sampler_recording
            .store(false, std::sync::atomic::Ordering::Relaxed);
        shared.sample_status.lock().message = err;
    }

    // Drain any 4D-encoder instrument switches into host parameter
    if let Some(new_src) = shared.take_dirty_source() {
        setter.begin_set_parameter(&params.source);
        setter.set_parameter(&params.source, new_src);
        setter.end_set_parameter(&params.source);
    }

    // Drain any A49 button bypass toggles into host parameters
    {
        let toggles: Vec<TargetAction> = shared.pending_bypass_toggles.lock().drain(..).collect();
        for act in toggles {
            match act {
                TargetAction::ToggleIrBypass => toggle_bool_param(setter, &params.ir_bypass),
                TargetAction::ToggleReverbBypass => {
                    toggle_bool_param(setter, &params.reverb_bypass)
                }
                TargetAction::ToggleDriveBypass => toggle_bool_param(setter, &params.drive_bypass),
                TargetAction::ToggleChorusBypass => {
                    toggle_bool_param(setter, &params.chorus_bypass)
                }
                TargetAction::ToggleDelayBypass => toggle_bool_param(setter, &params.delay_bypass),
                _ => {}
            }
        }
    }

    // Drain any A49 / MIDI updates into the DAW host parameter setter so automation stays in sync
    let dirty = shared.bridge.take_dirty_mask();
    if dirty != 0 {
        for &target in TargetParam::ALL {
            if (dirty & (1u64 << target.index())) != 0 {
                let norm = shared.bridge.get_normalized(target);
                let p = params.float_param(target);
                setter.begin_set_parameter(p);
                setter.set_parameter_normalized(p, norm);
                setter.end_set_parameter(p);
                shared.bridge.record_host_sync(target, norm);
            }
        }
    }

    // Check completed background file dialogs
    while let Ok(msg) = shared.dialog_rx.try_recv() {
        match msg {
            crate::DialogResult::IrPicked(path) => {
                shared.request_load_ir(path.clone());
                ui_state.scan_assets();
                ui_state.status_toast = format!("IR laden: {}", file_stem(&path));
            }
            crate::DialogResult::Sf2Picked(path) => {
                shared.request_load_sf2(path.clone());
                ui_state.scan_assets();
                ui_state.status_toast = format!("SoundFont laden: {}", file_stem(&path));
            }
            crate::DialogResult::SamplePicked(path) => {
                *params.last_sample_path.lock() = path.to_string_lossy().to_string();
                shared.request_load_sample(path.clone());
                ui_state.scan_assets();
                ui_state.status_toast = format!("Sample laden: {}", file_stem(&path));
            }
            crate::DialogResult::ProfileSavePicked(path) => {
                let json = shared.mapping.lock().to_json();
                match std::fs::write(&path, &json) {
                    Ok(_) => {
                        ui_state.status_toast = format!("Profiel opgeslagen: {}", file_stem(&path));
                    }
                    Err(e) => {
                        ui_state.status_toast = format!("Opslaan mislukt: {e}");
                    }
                }
            }
            crate::DialogResult::ProfileLoadPicked(path) => match std::fs::read_to_string(&path) {
                Ok(text) => match crate::mapping::MappingConfig::from_json(&text) {
                    Ok(cfg) => {
                        ui_state.osc_addr_edit = cfg.osc_target.clone();
                        *params.mapping_json.lock() = cfg.to_json();
                        *shared.mapping.lock() = cfg;
                        ui_state.status_toast = format!("Profiel geladen: {}", file_stem(&path));
                    }
                    Err(e) => ui_state.status_toast = e,
                },
                Err(e) => ui_state.status_toast = format!("Laden mislukt: {e}"),
            },
        }
    }

    // Persist mapping JSON whenever dirty flag set by A49 learn
    if shared
        .mapping_dirty
        .swap(false, std::sync::atomic::Ordering::Relaxed)
    {
        *params.mapping_json.lock() = shared.mapping.lock().to_json();
    }

    // ~30 FPS smooth repaint for live oscilloscope, FFT spectrum, meters & OLED mirror
    ctx.request_repaint_after(std::time::Duration::from_millis(33));

    let a49_status = shared.a49.status_snapshot();
    let learn_active_target = shared.learn.lock().current_target();
    let learn_state = shared.learn.lock().state.clone();
    let learn_feedback = shared.learn.lock().last_feedback.clone();

    let screen = ctx.screen_rect();
    let content_w = (screen.width() - 20.0).max(600.0);

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG_DARK)
                .inner_margin(egui::Margin::same(10)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(content_w);
            // 1. HEADER BAR
            draw_header(ui, params, shared, ui_state, &a49_status, &learn_state);
            ui.add_space(6.0);

            // 2. ACTIVE LEARN BANNER
            if learn_state != LearnState::Idle {
                draw_learn_banner(ui, shared, learn_active_target, &learn_feedback);
                ui.add_space(6.0);
            } else if !ui_state.status_toast.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&ui_state.status_toast)
                            .size(10.5)
                            .color(theme::GOLD_PRIMARY),
                    );
                });
            }

            // 3. INSTRUMENT / SOURCE SECTION (14 Klank + 2 Volume = 2x8 A49 bank)
            draw_instrument_section(
                ui,
                setter,
                params,
                shared,
                ui_state,
                learn_active_target,
                content_w,
            );
            ui.add_space(6.0);

            // 4. FX & VALETON GP-5 IR RACK
            draw_fx_rack(
                ui,
                setter,
                params,
                shared,
                ui_state,
                learn_active_target,
                content_w,
            );
            ui.add_space(6.0);

            // 5. LIVE KETTEN VISUALIZER + A49 OLED & COMPACT TRANSPORT (strictly inside viewport)
            let _ = draw_visualizer_stage(ui, shared, ui_state, &a49_status, screen);
        });
}

fn draw_header(
    ui: &mut egui::Ui,
    params: &Arc<KettenParams>,
    shared: &Arc<SharedState>,
    ui_state: &mut GuiState,
    a49_status: &a49::A49Status,
    learn_state: &LearnState,
) {
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            widgets::draw_ketten_logo(ui, Vec2::new(84.0, 28.0));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    egui::RichText::new("KETTEN RACK")
                        .size(15.5)
                        .strong()
                        .color(theme::GOLD_PRIMARY),
                );
                ui.label(
                    egui::RichText::new("28 INSTRUMENTS · 128+ SF2 · GP-5 IR · A49 HID")
                        .size(9.0)
                        .color(theme::TEXT_MUTED),
                );
            });

            ui.separator();

            // A49 Connection Pill
            let conn_color = if a49_status.connected {
                theme::ACCENT_GREEN
            } else {
                theme::ACCENT_RED_SOFT
            };
            let conn_text = if a49_status.connected && a49_status.hid_connected {
                "A49 DAW + HID"
            } else if a49_status.connected {
                "A49 DAW: VERBONDEN"
            } else if a49_status.hid_connected {
                "A49 HID: VERBONDEN"
            } else {
                "A49 DAW: LOS"
            };
            theme::pill_badge(ui, conn_text, conn_color);
            if ui
                .button(egui::RichText::new("Verbinden").size(10.5))
                .on_hover_text(&a49_status.status_message)
                .clicked()
            {
                shared.a49.reconnect();
            }

            ui.separator();

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Stereo Peak Meter
                let pl = shared.peak_l.load(std::sync::atomic::Ordering::Relaxed);
                let pr = shared.peak_r.load(std::sync::atomic::Ordering::Relaxed);
                widgets::peak_meter(ui, pl, pr);

                // Visible 1-click Profile Load/Save right in the header
                if ui
                    .button(egui::RichText::new("Laad").size(10.5))
                    .on_hover_text("Laad keybind/A49 profiel (.json)")
                    .clicked()
                {
                    shared.spawn_open_profile_dialog();
                }
                if ui
                    .button(egui::RichText::new("Bewaar").size(10.5))
                    .on_hover_text("Bewaar huidige keybind/A49 profiel (.json)")
                    .clicked()
                {
                    shared.spawn_save_profile_dialog();
                }

                // Compact A49 / OSC / Profile settings menu (keeps header & bottom super clean)
                ui.menu_button(
                    egui::RichText::new("A49 Instellingen")
                        .size(10.5)
                        .strong()
                        .color(theme::GOLD_PRIMARY),
                    |ui| {
                        ui.set_min_width(250.0);
                        ui.label(
                            egui::RichText::new("A49 & REAPER OSC")
                                .strong()
                                .color(theme::GOLD_PRIMARY),
                        );
                        ui.separator();

                        let mut osc_enabled = shared.mapping.lock().osc_enabled;
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut osc_enabled, "OSC").changed() {
                                shared.mapping.lock().osc_enabled = osc_enabled;
                                *params.mapping_json.lock() = shared.mapping.lock().to_json();
                            }
                            let addr_edit = ui.add_sized(
                                [140.0, 20.0],
                                egui::TextEdit::singleline(&mut ui_state.osc_addr_edit),
                            );
                            if addr_edit.changed() {
                                shared.mapping.lock().osc_target = ui_state.osc_addr_edit.clone();
                                *params.mapping_json.lock() = shared.mapping.lock().to_json();
                            }
                        });

                        let mut sens = shared.mapping.lock().encoder_sensitivity;
                        let mut dz = shared.mapping.lock().touch_deadzone;
                        let mut cfg_changed = false;
                        if ui
                            .add(
                                egui::Slider::new(&mut sens, 0.0005..=0.015)
                                    .text("Gevoeligheid")
                                    .fixed_decimals(4),
                            )
                            .changed()
                        {
                            cfg_changed = true;
                        }
                        if ui
                            .add(egui::Slider::new(&mut dz, 0..=15).text("Touch-filter"))
                            .on_hover_text(
                                "Negeert lichte aanrakingen van de capacitieve A49-knoppen tot je echt draait",
                            )
                            .changed()
                        {
                            cfg_changed = true;
                        }
                        if cfg_changed {
                            let mut cfg = shared.mapping.lock();
                            cfg.encoder_sensitivity = sens;
                            cfg.touch_deadzone = dz;
                            *params.mapping_json.lock() = cfg.to_json();
                        }

                        if !ui_state.available_profiles.is_empty() {
                            ui.separator();
                            ui.label(
                                egui::RichText::new("Opgeslagen keybind profielen:")
                                    .size(9.5)
                                    .color(theme::TEXT_MUTED),
                            );
                            for path in ui_state.available_profiles.clone() {
                                let name = file_stem(&path);
                                if ui.button(&name).clicked() {
                                    match std::fs::read_to_string(&path) {
                                        Ok(text) => match crate::mapping::MappingConfig::from_json(&text) {
                                            Ok(cfg) => {
                                                ui_state.osc_addr_edit = cfg.osc_target.clone();
                                                *params.mapping_json.lock() = cfg.to_json();
                                                *shared.mapping.lock() = cfg;
                                                ui_state.status_toast = format!("Profiel geladen: {name}");
                                            }
                                            Err(e) => ui_state.status_toast = e,
                                        },
                                        Err(e) => ui_state.status_toast = format!("Laden mislukt: {e}"),
                                    }
                                    ui.close_menu();
                                }
                            }
                        }

                        ui.separator();
                        if ui
                            .button(
                                egui::RichText::new("Reset naar 16-knop standaard")
                                    .size(10.0)
                                    .color(theme::GOLD_PRIMARY),
                            )
                            .on_hover_text(
                                "Zet K1-K8 en Shift+K1-K8 terug naar de 14 klank- & 2 volumeknoppen bovenaan",
                            )
                            .clicked()
                        {
                            let cfg = MappingConfig::default();
                            ui_state.osc_addr_edit = cfg.osc_target.clone();
                            *params.mapping_json.lock() = cfg.to_json();
                            *shared.mapping.lock() = cfg;
                            ui_state.status_toast =
                                "16-knop standaard mapping geladen (K1-K8 / SK1-SK8)".to_string();
                            ui.close_menu();
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .button(egui::RichText::new("Bewaar profiel").size(10.0))
                                .clicked()
                            {
                                shared.spawn_save_profile_dialog();
                                ui.close_menu();
                            }
                            if ui
                                .button(egui::RichText::new("Laad profiel...").size(10.0))
                                .clicked()
                            {
                                shared.spawn_open_profile_dialog();
                                ui.close_menu();
                            }
                        });

                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!(
                                "OSC: {}\nRAW: {}",
                                a49_status.last_osc, a49_status.last_raw_daw
                            ))
                            .size(9.0)
                            .monospace()
                            .color(theme::TEXT_MUTED),
                        );
                    },
                );

                // Show compact Stop Learn button only when a per-knob Learn is active
                if *learn_state != LearnState::Idle {
                    let btn = egui::Button::new(
                        egui::RichText::new("Stop Learn")
                            .size(11.0)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(theme::ACCENT_RED)
                    .corner_radius(CornerRadius::same(6));
                    if ui.add(btn).clicked() {
                        shared.learn.lock().stop();
                        shared.a49.set_learn_hold(false);
                        shared.a49.show_oled(0, "KETTEN", "Learn gestopt");
                    }
                }
            });
        });
    });
}

fn draw_learn_banner(
    ui: &mut egui::Ui,
    shared: &Arc<SharedState>,
    target: Option<TargetParam>,
    feedback: &str,
) {
    theme::card_frame_active(theme::GOLD_PRIMARY).show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::pill_badge(ui, "LEARN", theme::GOLD_BRIGHT);
            if let Some(t) = target {
                ui.label(
                    egui::RichText::new(format!("Draai een fysieke knop voor {}...", t.label()))
                        .size(12.5)
                        .strong()
                        .color(theme::GOLD_BRIGHT),
                );
            }
            if !feedback.is_empty() {
                ui.label(
                    egui::RichText::new(format!("({feedback})"))
                        .size(10.5)
                        .color(theme::TEXT_MUTED),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Stoppen").clicked() {
                    shared.learn.lock().stop();
                    shared.a49.set_learn_hold(false);
                    shared.a49.show_oled(0, "KETTEN", "Learn klaar");
                }
            });
        });
    });
}

fn draw_instrument_section(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    params: &Arc<KettenParams>,
    shared: &Arc<SharedState>,
    ui_state: &mut GuiState,
    learn_target: Option<TargetParam>,
    content_w: f32,
) {
    let inner_w = (content_w - 24.0).max(560.0);
    let right_w = 468.0_f32;
    let left_w = (inner_w - right_w - 18.0).max(320.0);

    theme::card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.vertical(|ui| {
                ui.set_width(left_w);
                let cur = params.source.value();
                let sf2_info = shared.sf2_status.lock().clone();
                let cat_acc = category_accent(cur.category());

                // Single sleek categorized Instrument Menu Bar
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("◀").size(11.0).strong())
                                .fill(theme::BG_SURFACE_ALT)
                                .corner_radius(CornerRadius::same(4)),
                        )
                        .on_hover_text("Vorig instrument")
                        .clicked()
                    {
                        let next = shared.step_source(-1);
                        setter.begin_set_parameter(&params.source);
                        setter.set_parameter(&params.source, next);
                        setter.end_set_parameter(&params.source);
                    }

                    let menu_label = if cur == SoundSource::SoundFont && !sf2_info.presets.is_empty() {
                        let idx = sf2_info.selected_preset.min(sf2_info.presets.len() - 1);
                        format!(
                            "[{}]  {} — {}  v",
                            cur.category().label(),
                            sf2_info.loaded_name,
                            sf2_info.presets[idx].name
                        )
                    } else {
                        format!("[{}]  {}  v", cur.category().label(), cur.display_name())
                    };

                    ui.menu_button(
                        egui::RichText::new(menu_label)
                            .size(11.5)
                            .strong()
                            .color(cat_acc),
                        |ui| {
                            ui.set_min_width(220.0);
                            for &cat in SourceCategory::ALL {
                                if cat == SourceCategory::SoundFont {
                                    ui.menu_button(
                                        egui::RichText::new("SoundFont (.sf2) — Open Source")
                                            .color(category_accent(cat))
                                            .strong(),
                                        |ui| {
                                            ui.set_min_width(210.0);
                                            if !ui_state.available_sf2s.is_empty() {
                                                ui.label(
                                                    egui::RichText::new("Bestanden in map:")
                                                        .size(9.5)
                                                        .color(theme::TEXT_MUTED),
                                                );
                                                for path in ui_state.available_sf2s.clone() {
                                                    let lbl = file_stem(&path);
                                                    let is_loaded = cur == SoundSource::SoundFont
                                                        && sf2_info.loaded_name == lbl;
                                                    if ui.selectable_label(is_loaded, lbl).clicked() {
                                                        *params.last_sf2_path.lock() =
                                                            path.to_string_lossy().to_string();
                                                        select_source(
                                                            setter,
                                                            params,
                                                            shared,
                                                            SoundSource::SoundFont,
                                                        );
                                                        shared.request_load_sf2(path);
                                                        ui.close_menu();
                                                    }
                                                }
                                                ui.separator();
                                            }
                                            if !sf2_info.presets.is_empty() {
                                                let groups: &[(&str, i32, i32, bool)] = &[
                                                    ("Piano & Chromatic (0–15)", 0, 15, false),
                                                    ("Organ & Guitar (16–31)", 16, 31, false),
                                                    ("Bass & Strings (32–55)", 32, 55, false),
                                                    ("Brass & Reed/Pipe (56–79)", 56, 79, false),
                                                    ("Synth Lead & Pad (80–103)", 80, 103, false),
                                                    ("World & FX (104–127)", 104, 127, false),
                                                    ("GM Drums (Bank 128)", 0, 127, true),
                                                ];
                                                for &(glabel, p_lo, p_hi, is_drum) in groups {
                                                    let matches: Vec<(usize, String)> = sf2_info
                                                        .presets
                                                        .iter()
                                                        .enumerate()
                                                        .filter(|(_, p)| {
                                                            if is_drum {
                                                                p.bank == 128
                                                            } else {
                                                                p.bank != 128
                                                                    && p.program >= p_lo
                                                                    && p.program <= p_hi
                                                            }
                                                        })
                                                        .map(|(i, p)| {
                                                            (i, format!("{:03} {}", p.program, p.name))
                                                        })
                                                        .collect();
                                                    if !matches.is_empty() {
                                                        ui.menu_button(glabel, |ui| {
                                                            egui::ScrollArea::vertical()
                                                                .max_height(320.0)
                                                                .show(ui, |ui| {
                                                                    for (idx, txt) in matches {
                                                                        let sel = cur
                                                                            == SoundSource::SoundFont
                                                                            && idx
                                                                                == sf2_info
                                                                                    .selected_preset;
                                                                        if ui
                                                                            .selectable_label(sel, txt)
                                                                            .clicked()
                                                                        {
                                                                            select_source(
                                                                                setter,
                                                                                params,
                                                                                shared,
                                                                                SoundSource::SoundFont,
                                                                            );
                                                                            shared
                                                                                .request_select_sf2_preset(
                                                                                    idx,
                                                                                );
                                                                            ui.close_menu();
                                                                        }
                                                                    }
                                                                });
                                                        });
                                                    }
                                                }
                                                ui.separator();
                                            }
                                            if ui.button("Laad ander .sf2 bestand...").clicked() {
                                                shared.spawn_open_sf2_dialog();
                                                ui.close_menu();
                                            }
                                        },
                                    );
                                } else {
                                    ui.menu_button(
                                        egui::RichText::new(cat.label())
                                            .color(category_accent(cat))
                                            .strong(),
                                        |ui| {
                                            ui.set_min_width(185.0);
                                            for &src in SoundSource::for_category(cat) {
                                                let sel = cur == src;
                                                if ui
                                                    .selectable_label(sel, src.display_name())
                                                    .clicked()
                                                {
                                                    select_source(setter, params, shared, src);
                                                    ui.close_menu();
                                                }
                                            }
                                        },
                                    );
                                }
                            }
                        },
                    );

                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("▶").size(11.0).strong())
                                .fill(theme::BG_SURFACE_ALT)
                                .corner_radius(CornerRadius::same(4)),
                        )
                        .on_hover_text("Volgend instrument")
                        .clicked()
                    {
                        let next = shared.step_source(1);
                        setter.begin_set_parameter(&params.source);
                        setter.set_parameter(&params.source, next);
                        setter.end_set_parameter(&params.source);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let test_btn = egui::Button::new(
                            egui::RichText::new("Test Geluid")
                                .size(10.0)
                                .strong()
                                .color(theme::BG_DARK),
                        )
                        .fill(theme::GOLD_BRIGHT)
                        .corner_radius(CornerRadius::same(5));
                        if ui
                            .add(test_btn)
                            .on_hover_text("Speelt een passend akkoord, arpeggio, riff of drum-demo")
                            .clicked()
                        {
                            shared.trigger_test_chord();
                        }
                    });
                });

                ui.add_space(4.0);
                // Contextual sub-row: SF2 picker / Voice Sampler / Perc Kit legends / Tips
                if cur == SoundSource::SoundFont {
                    ui.horizontal(|ui| {
                        if ui
                            .button(egui::RichText::new("Laad .sf2").size(10.0))
                            .clicked()
                        {
                            shared.spawn_open_sf2_dialog();
                        }
                        if ui
                            .button(egui::RichText::new("Scan").size(10.0))
                            .on_hover_text("Her-scan assets/soundfonts/ en assets/irs/")
                            .clicked()
                        {
                            ui_state.scan_assets();
                        }
                        egui::ComboBox::from_id_salt("sf2_file_combo")
                            .selected_text(if sf2_info.loaded_name.is_empty() {
                                "Kies .sf2 uit map..."
                            } else {
                                sf2_info.loaded_name.as_str()
                            })
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                if ui_state.available_sf2s.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Geen .sf2 in assets/soundfonts/")
                                            .size(10.0)
                                            .color(theme::TEXT_MUTED),
                                    );
                                }
                                for path in ui_state.available_sf2s.clone() {
                                    let label = file_stem(&path);
                                    if ui.selectable_label(false, label).clicked() {
                                        shared.request_load_sf2(path);
                                    }
                                }
                            });

                        if !sf2_info.presets.is_empty() {
                            let cur_idx = sf2_info.selected_preset.min(sf2_info.presets.len() - 1);
                            let cur_label = sf2_info.presets[cur_idx].name.clone();
                            egui::ComboBox::from_id_salt("sf2_preset_combo")
                                .selected_text(cur_label)
                                .width(135.0)
                                .show_ui(ui, |ui| {
                                    for (idx, p) in sf2_info.presets.iter().enumerate() {
                                        let txt = format!("{}:{} {}", p.bank, p.program, p.name);
                                        if ui
                                            .selectable_label(idx == sf2_info.selected_preset, txt)
                                            .clicked()
                                        {
                                            shared.request_select_sf2_preset(idx);
                                        }
                                    }
                                });
                        }
                    });
                } else if cur == SoundSource::VoiceSampler {
                    let is_rec = shared
                        .sampler_recording
                        .load(std::sync::atomic::Ordering::Relaxed);
                    let rec_secs = shared
                        .sampler_rec_secs
                        .load(std::sync::atomic::Ordering::Relaxed);
                    let mic_lvl = shared
                        .input_peak
                        .load(std::sync::atomic::Ordering::Relaxed);
                    let sample_info = shared.sample_status.lock().clone();

                    ui.horizontal(|ui| {
                        let rec_lbl = if is_rec {
                            format!("■ Stop ({rec_secs:.1}s)")
                        } else {
                            "● Rec Stem".to_string()
                        };
                        let rec_btn = egui::Button::new(
                            egui::RichText::new(rec_lbl)
                                .size(10.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(if is_rec {
                            theme::ACCENT_RED
                        } else {
                            Color32::from_rgb(0x8B, 0x1E, 0x1E)
                        })
                        .corner_radius(CornerRadius::same(4));
                        if ui
                            .add(rec_btn)
                            .on_hover_text("Neem max 10 sec op via gekozen Windows microfoon of REAPER Track In")
                            .clicked()
                        {
                            if is_rec {
                                shared.request_stop_recording();
                                ui_state.scan_assets();
                            } else {
                                shared.request_start_recording();
                            }
                        }

                        // Compact live mic input meter
                        ui.add(
                            egui::ProgressBar::new(mic_lvl.clamp(0.0, 1.0))
                                .desired_width(44.0)
                                .desired_height(8.0)
                                .fill(if mic_lvl > 0.85 {
                                    theme::ACCENT_RED_SOFT
                                } else {
                                    theme::ACCENT_GREEN
                                }),
                        );

                        // Mic device dropdown (direct Windows WASAPI or REAPER Track In)
                        let cur_mic = shared.selected_mic.lock().clone();
                        let mic_label = if cur_mic.is_empty() {
                            "REAPER Track In".to_string()
                        } else {
                            cur_mic.chars().take(18).collect::<String>()
                        };
                        egui::ComboBox::from_id_salt("mic_device_combo")
                            .selected_text(mic_label)
                            .width(126.0)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(cur_mic.is_empty(), "REAPER Track In")
                                    .clicked()
                                {
                                    *shared.selected_mic.lock() = String::new();
                                }
                                for name in ui_state.available_mics.clone() {
                                    let sel = cur_mic == name;
                                    if ui.selectable_label(sel, &name).clicked() {
                                        *shared.selected_mic.lock() = name;
                                    }
                                }
                            });

                        if ui
                            .button(egui::RichText::new("Laad .wav").size(9.5))
                            .clicked()
                        {
                            shared.spawn_open_sample_dialog();
                        }
                        if ui
                            .button(egui::RichText::new("Scan").size(9.5))
                            .clicked()
                        {
                            ui_state.scan_assets();
                        }

                        egui::ComboBox::from_id_salt("sample_file_combo")
                            .selected_text(sample_info.loaded_name.as_str())
                            .width(108.0)
                            .show_ui(ui, |ui| {
                                for path in ui_state.available_samples.clone() {
                                    let lbl = file_stem(&path);
                                    if ui.selectable_label(false, lbl).clicked() {
                                        *params.last_sample_path.lock() =
                                            path.to_string_lossy().to_string();
                                        shared.request_load_sample(path);
                                    }
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        let mut loop_on = shared
                            .sampler_loop
                            .load(std::sync::atomic::Ordering::Relaxed);
                        if ui.checkbox(&mut loop_on, "Loop").changed() {
                            shared
                                .sampler_loop
                                .store(loop_on, std::sync::atomic::Ordering::Relaxed);
                        }
                        let mut auto_root = shared
                            .sampler_auto_root
                            .load(std::sync::atomic::Ordering::Relaxed);
                        if ui.checkbox(&mut auto_root, "Auto Root").changed() {
                            shared
                                .sampler_auto_root
                                .store(auto_root, std::sync::atomic::Ordering::Relaxed);
                        }
                        let root = shared
                            .sampler_root_note
                            .load(std::sync::atomic::Ordering::Relaxed);
                        ui.label(
                            egui::RichText::new("Root:")
                                .size(9.5)
                                .color(theme::TEXT_MUTED),
                        );
                        if ui.small_button("-").clicked() {
                            shared
                                .sampler_root_note
                                .store(root.saturating_sub(1).max(24), std::sync::atomic::Ordering::Relaxed);
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "{} ({root})",
                                dsp::sampler::midi_note_name(root)
                            ))
                            .size(9.5)
                            .monospace()
                            .strong()
                            .color(theme::GOLD_BRIGHT),
                        );
                        if ui.small_button("+").clicked() {
                            shared
                                .sampler_root_note
                                .store(root.saturating_add(1).min(96), std::sync::atomic::Ordering::Relaxed);
                        }
                    });

                    let msg_col = if sample_info.message.starts_with("Geen microfoon")
                        || sample_info.message.starts_with("Kan mic")
                    {
                        theme::ACCENT_RED_SOFT
                    } else {
                        theme::TEXT_MUTED
                    };
                    ui.label(
                        egui::RichText::new(sample_info.message)
                            .size(9.0)
                            .color(msg_col),
                    );
                } else if cur == SoundSource::HardPercKit {
                    ui.label(
                        egui::RichText::new("C2:HS · C#2:Raw · D2:Snare · D#2:Clap · E2:FC · F2:Piep · F#2/G#2/A#2:Hats · G2:RevBass · C3:Clang · E3+:Pitched")
                            .size(9.0)
                            .monospace()
                            .color(theme::OLED_TEXT),
                    );
                } else if cur == SoundSource::ClassicDrumKit {
                    ui.label(
                        egui::RichText::new("C2:808 · C#2:909 · D2:Snare · D#2:Clap · F#2/A#2:Hats · B2:Cowbell · C3:Crash · D3:Ride")
                            .size(9.0)
                            .monospace()
                            .color(theme::OLED_TEXT),
                    );
                } else {
                    let tip = match cur {
                        SoundSource::DoomGuitar | SoundSource::DoomFuzzBass => {
                            "Tip: zet GP-5 IR (2x12 Cab) + Drive aan voor zware doom-sound!"
                        }
                        SoundSource::DoomOrgan | SoundSource::DoomBell | SoundSource::DoomStrings => {
                            "Tip: probeer Cathedral Hall IR + Reverb voor maximale diepte."
                        }
                        SoundSource::HardstyleKick => {
                            "Pitched Hardstyle kick: speel melodieën op je A49 (Crunch, Tok/Punch)."
                        }
                        SoundSource::FrenchcoreKick => {
                            "Pitched Frenchcore kick (200 BPM tight): Crunch, Formant Tok."
                        }
                        SoundSource::RhodesEp | SoundSource::FmKeys | SoundSource::HammondOrgan | SoundSource::Harpsichord => {
                            "Open-source Keys & Organ. Gebruik het menu of ◀ / ▶ om door 28+ klanken te bladeren."
                        }
                        SoundSource::AnalogPoly | SoundSource::Acid303 | SoundSource::SupersawLead | SoundSource::AmbientPad | SoundSource::Chiptune8Bit => {
                            "Open-source Synth engine. Draai aan Cutoff/Tone en Reso/Drive voor karakter!"
                        }
                        SoundSource::Sub808Bass | SoundSource::HarpPluck | SoundSource::Marimba | SoundSource::BrassEnsemble | SoundSource::ChoirPad | SoundSource::Flute => {
                            "Tip: voeg Reverb of Chorus toe voor extra breedte op akoestische en orkestklanken."
                        }
                        _ => "28 ingebouwde open-source instrumenten + 128+ SoundFont (.sf2) klanken in het menu!",
                    };
                    ui.label(
                        egui::RichText::new(tip)
                            .size(9.3)
                            .color(theme::TEXT_MUTED),
                    );
                }

                ui.horizontal(|ui| {
                    let midi_msg = shared.last_midi_info.lock().clone();
                    let voices = shared
                        .active_voices
                        .load(std::sync::atomic::Ordering::Relaxed);
                    let midi_col = if voices > 0 {
                        theme::ACCENT_GREEN
                    } else {
                        theme::TEXT_MUTED
                    };
                    theme::pill_badge(ui, &format!("MIDI: {midi_msg} · {voices} st"), midi_col);
                });

                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "14 Klank + 2 Vol · Rij 1: K1-K8 · Rij 2: Shift+K1-K8 · R-klik: Learn",
                    )
                    .size(9.0)
                    .color(theme::TEXT_MUTED),
                );
            });

            ui.separator();

            // 2x8 knob bank: 14 instrument/shaping functions + 2 volume knobs (K1..K8 & Shift+K1..K8)
            let cur = params.source.value();
            let (l_bright, l_grit, l_rel, accent) = match cur.category() {
                SourceCategory::Doom => ("Tone", "Grit", "Release", theme::ACCENT_RED_SOFT),
                SourceCategory::HardDrums => ("Crunch", "Tok", "Tail", theme::ACCENT_BLUE),
                SourceCategory::Synth => {
                    ("Tone", "Reso", "Release", Color32::from_rgb(0xC0, 0x84, 0xFC))
                }
                SourceCategory::BassOrch => ("Tone", "Karakter", "Release", theme::ACCENT_GREEN),
                SourceCategory::Keys if cur != SoundSource::Piano => {
                    ("Bell", "Bark", "Release", theme::GOLD_BRIGHT)
                }
                SourceCategory::SamplerIo if cur == SoundSource::VoiceSampler => {
                    ("Tone", "Attack", "Release", theme::GOLD_PRIMARY)
                }
                _ => ("Helder", "Hamer", "Release", theme::GOLD_PRIMARY),
            };
            let mod_accent = Color32::from_rgb(0xD4, 0xA8, 0x6A);
            ui.vertical(|ui| {
                ui.set_width(right_w);
                ui.spacing_mut().item_spacing.y = 6.0;
                // Row 1: K1..K8
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (target, lbl, acc) in [
                        (TargetParam::PianoBrightness, l_bright, accent),
                        (TargetParam::PianoHammer, l_grit, accent),
                        (TargetParam::InstAttack, "Attack", accent),
                        (TargetParam::PianoRelease, l_rel, accent),
                        (TargetParam::InstFilterCutoff, "Filter", accent),
                        (TargetParam::InstFilterReso, "Reso", accent),
                        (TargetParam::InstBass, "Bass", accent),
                        (TargetParam::PianoLevel, "Inst Vol", theme::GOLD_BRIGHT),
                    ] {
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            target,
                            Some(lbl),
                            acc,
                            learn_target == Some(target),
                            None,
                            34.0,
                        );
                    }
                });
                // Row 2: SK1..SK8 (Shift + K1..K8)
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (target, lbl, acc) in [
                        (TargetParam::InstVibrato, "Vibrato", mod_accent),
                        (TargetParam::InstTremolo, "Tremolo", mod_accent),
                        (TargetParam::InstModRate, "LFO Hz", mod_accent),
                        (TargetParam::InstAir, "Air", mod_accent),
                        (TargetParam::InstWidth, "Breedte", mod_accent),
                        (TargetParam::InstSub, "Sub Oct", mod_accent),
                        (TargetParam::InstCrush, "Lo-Fi", mod_accent),
                        (TargetParam::MasterGain, "Master", theme::GOLD_BRIGHT),
                    ] {
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            target,
                            Some(lbl),
                            acc,
                            learn_target == Some(target),
                            None,
                            34.0,
                        );
                    }
                });
            });
        });
    });
}

fn draw_fx_rack(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    params: &Arc<KettenParams>,
    shared: &Arc<SharedState>,
    ui_state: &mut GuiState,
    learn_target: Option<TargetParam>,
    content_w: f32,
) {
    let (sel_fx, current_item, fx_editing) = {
        let nav = shared.fx_nav.lock();
        (nav.selected_fx, nav.current_item(), nav.editing)
    };
    let focus_col = if fx_editing {
        theme::FOCUS_4D_EDIT
    } else {
        theme::FOCUS_4D
    };
    let card_frame_for = |slot_idx: usize, is_on: bool, on_col: Color32| {
        if sel_fx == slot_idx {
            theme::card_frame_focus(focus_col)
        } else if is_on {
            theme::card_frame_active(on_col)
        } else {
            theme::card_frame()
        }
    };
    let knob_focus_for = |slot_idx: usize, target: TargetParam| -> Option<Color32> {
        if sel_fx == slot_idx && current_item == FxNavItem::Param(target) {
            Some(focus_col)
        } else {
            None
        }
    };
    let draw_4d_badge = |ui: &mut egui::Ui, slot_idx: usize| {
        if sel_fx == slot_idx {
            let txt = if fx_editing { "4D EDIT" } else { "4D" };
            theme::pill_badge(ui, txt, focus_col);
        }
    };
    let draw_header_toggle = |ui: &mut egui::Ui,
                              slot_idx: usize,
                              label: &str,
                              is_on: bool,
                              accent: Color32|
     -> bool {
        let is_focused = sel_fx == slot_idx && current_item == FxNavItem::ToggleBypass;
        if is_focused {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(
                    focus_col.r(),
                    focus_col.g(),
                    focus_col.b(),
                    28,
                ))
                .stroke(Stroke::new(1.5_f32, focus_col))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(4, 1))
                .show(ui, |ui| widgets::led_toggle(ui, label, is_on, focus_col))
                .inner
        } else {
            widgets::led_toggle(ui, label, is_on, accent)
        }
    };

    let fx_inner_w = ((content_w - 24.0) / 5.0 - 24.0).max(168.0);

    ui.allocate_ui_with_layout(
        Vec2::new(content_w, 168.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.columns(5, |cols| {
                // 1. DRIVE
                let drive_on = !params.drive_bypass.value();
                card_frame_for(0, drive_on, theme::GOLD_DEEP).show(&mut cols[0], |ui| {
                    ui.set_width(fx_inner_w);
                    ui.set_max_width(fx_inner_w);
                    ui.set_min_height(164.0);
                    ui.horizontal(|ui| {
                        if draw_header_toggle(ui, 0, "DRIVE", drive_on, theme::GOLD_PRIMARY) {
                            toggle_bool_param(setter, &params.drive_bypass);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_4d_badge(ui, 0);
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::DriveAmount,
                            Some("Drive"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::DriveAmount),
                            knob_focus_for(0, TargetParam::DriveAmount),
                            38.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::DriveTone,
                            Some("Tone"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::DriveTone),
                            knob_focus_for(0, TargetParam::DriveTone),
                            38.0,
                        );
                    });
                    ui.label(
                        egui::RichText::new("Asym. warm tube clip")
                            .size(9.0)
                            .color(theme::TEXT_MUTED),
                    );
                });

                // 2. VALETON GP-5 IR CONVOLVER (matching Ketten Gold palette & exact column width)
                let ir_on = !params.ir_bypass.value();
                card_frame_for(1, ir_on, theme::GOLD_DEEP).show(&mut cols[1], |ui| {
                    ui.set_width(fx_inner_w);
                    ui.set_max_width(fx_inner_w);
                    ui.set_min_height(164.0);
                    ui.horizontal(|ui| {
                        if draw_header_toggle(ui, 1, "GP-5 IR", ir_on, theme::GOLD_PRIMARY) {
                            toggle_bool_param(setter, &params.ir_bypass);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(egui::RichText::new(".wav").size(9.0))
                                .on_hover_text("Laad eigen Valeton GP-5 .wav Impulse Response")
                                .clicked()
                            {
                                shared.spawn_open_ir_dialog();
                            }
                            draw_4d_badge(ui, 1);
                        });
                    });

                    let ir_status = shared.ir_status.lock().clone();
                    let ir_file_focus = sel_fx == 1 && current_item == FxNavItem::IrFile;
                    let ir_frame = if ir_file_focus {
                        egui::Frame::new()
                            .stroke(Stroke::new(1.6_f32, focus_col))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(egui::Margin::same(2))
                    } else {
                        egui::Frame::NONE
                    };
                    ir_frame.show(ui, |ui| {
                        let combo_w = (fx_inner_w - 8.0).max(110.0);
                        egui::ComboBox::from_id_salt("ir_combo")
                            .selected_text(if ir_status.loaded_name.is_empty() {
                                "Kies IR..."
                            } else {
                                ir_status.loaded_name.as_str()
                            })
                            .width(combo_w)
                            .truncate()
                            .show_ui(ui, |ui| {
                                for path in ui_state.available_irs.clone() {
                                    let label = file_stem(&path);
                                    let is_sel = label == ir_status.loaded_name;
                                    if ui.selectable_label(is_sel, label).clicked() {
                                        shared.request_load_ir(path);
                                    }
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::IrMix,
                            Some("Mix"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::IrMix),
                            knob_focus_for(1, TargetParam::IrMix),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::IrLowCut,
                            Some("LowCut"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::IrLowCut),
                            knob_focus_for(1, TargetParam::IrLowCut),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::IrHighCut,
                            Some("HighCut"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::IrHighCut),
                            knob_focus_for(1, TargetParam::IrHighCut),
                            34.0,
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(ir_status.info_text)
                                .size(8.8)
                                .color(theme::TEXT_MUTED),
                        )
                        .truncate(),
                    );
                });

                // 3. CHORUS
                let ch_on = !params.chorus_bypass.value();
                card_frame_for(2, ch_on, theme::GOLD_DEEP).show(&mut cols[2], |ui| {
                    ui.set_width(fx_inner_w);
                    ui.set_max_width(fx_inner_w);
                    ui.set_min_height(164.0);
                    ui.horizontal(|ui| {
                        if draw_header_toggle(ui, 2, "CHORUS", ch_on, theme::GOLD_PRIMARY) {
                            toggle_bool_param(setter, &params.chorus_bypass);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_4d_badge(ui, 2);
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::ChorusRate,
                            Some("Rate"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::ChorusRate),
                            knob_focus_for(2, TargetParam::ChorusRate),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::ChorusDepth,
                            Some("Depth"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::ChorusDepth),
                            knob_focus_for(2, TargetParam::ChorusDepth),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::ChorusMix,
                            Some("Mix"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::ChorusMix),
                            knob_focus_for(2, TargetParam::ChorusMix),
                            34.0,
                        );
                    });
                    ui.label(
                        egui::RichText::new("Stereo quadrature LFO")
                            .size(9.0)
                            .color(theme::TEXT_MUTED),
                    );
                });

                // 4. DELAY
                let dl_on = !params.delay_bypass.value();
                card_frame_for(3, dl_on, theme::GOLD_DEEP).show(&mut cols[3], |ui| {
                    ui.set_width(fx_inner_w);
                    ui.set_max_width(fx_inner_w);
                    ui.set_min_height(164.0);
                    ui.horizontal(|ui| {
                        if draw_header_toggle(ui, 3, "DELAY", dl_on, theme::GOLD_PRIMARY) {
                            toggle_bool_param(setter, &params.delay_bypass);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_4d_badge(ui, 3);
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::DelayTime,
                            Some("Tijd"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::DelayTime),
                            knob_focus_for(3, TargetParam::DelayTime),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::DelayFeedback,
                            Some("Fdbk"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::DelayFeedback),
                            knob_focus_for(3, TargetParam::DelayFeedback),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::DelayMix,
                            Some("Mix"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::DelayMix),
                            knob_focus_for(3, TargetParam::DelayMix),
                            34.0,
                        );
                    });
                    ui.label(
                        egui::RichText::new("Analog ping-pong tape")
                            .size(9.0)
                            .color(theme::TEXT_MUTED),
                    );
                });

                // 5. REVERB
                let rv_on = !params.reverb_bypass.value();
                card_frame_for(4, rv_on, theme::GOLD_DEEP).show(&mut cols[4], |ui| {
                    ui.set_width(fx_inner_w);
                    ui.set_max_width(fx_inner_w);
                    ui.set_min_height(164.0);
                    ui.horizontal(|ui| {
                        if draw_header_toggle(ui, 4, "REVERB", rv_on, theme::GOLD_PRIMARY) {
                            toggle_bool_param(setter, &params.reverb_bypass);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_4d_badge(ui, 4);
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::ReverbSize,
                            Some("Size"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::ReverbSize),
                            knob_focus_for(4, TargetParam::ReverbSize),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::ReverbDamping,
                            Some("Damp"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::ReverbDamping),
                            knob_focus_for(4, TargetParam::ReverbDamping),
                            34.0,
                        );
                        draw_param_knob_labeled(
                            ui,
                            setter,
                            params,
                            shared,
                            TargetParam::ReverbMix,
                            Some("Mix"),
                            theme::GOLD_PRIMARY,
                            learn_target == Some(TargetParam::ReverbMix),
                            knob_focus_for(4, TargetParam::ReverbMix),
                            34.0,
                        );
                    });
                    ui.label(
                        egui::RichText::new("Stereo 8-comb hall")
                            .size(9.0)
                            .color(theme::TEXT_MUTED),
                    );
                });
            });
        },
    );
}

fn draw_visualizer_stage(
    ui: &mut egui::Ui,
    shared: &Arc<SharedState>,
    ui_state: &mut GuiState,
    a49_status: &a49::A49Status,
    screen: egui::Rect,
) -> egui::Rect {
    let cursor = ui.cursor().min;
    let outer_w = (screen.right() - 10.0 - cursor.x).max(400.0);
    let outer_h = (screen.bottom() - 10.0 - cursor.y).max(118.0);
    let inner_w = (outer_w - 24.0).max(360.0);
    let inner_h = (outer_h - 24.0).max(94.0);
    let left_w = 224.0_f32;
    let gap = 10.0_f32;
    let vis_w = (inner_w - left_w - gap).max(200.0);

    let inner = theme::card_frame().show(ui, |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, inner_h),
            egui::Layout::left_to_right(egui::Align::TOP),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;

                // Left compact control column: OLED mirror + 4 transport buttons + Loop badge
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, inner_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui::Frame::new()
                            .fill(theme::OLED_BG)
                            .stroke(Stroke::new(1.2_f32, theme::ACCENT_BLUE))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(left_w - 24.0);
                                ui.label(
                                    egui::RichText::new(&a49_status.oled_line1)
                                        .size(13.0)
                                        .monospace()
                                        .strong()
                                        .color(theme::OLED_TEXT),
                                );
                                ui.label(
                                    egui::RichText::new(&a49_status.oled_line2)
                                        .size(10.5)
                                        .monospace()
                                        .color(theme::GOLD_BRIGHT),
                                );
                            });

                        ui.add_space(6.0);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            for (btn_id, label, led_on, is_rec) in [
                                (a49::BTN_PLAY, "PLAY", a49_status.play_led, false),
                                (a49::BTN_STOP, "STOP", false, false),
                                (a49::BTN_REC, "REC", a49_status.rec_led, true),
                                (a49::BTN_LOOP, "LOOP", a49_status.loop_led, false),
                            ] {
                                let fill = if led_on {
                                    if is_rec {
                                        theme::ACCENT_RED
                                    } else {
                                        theme::GOLD_DEEP
                                    }
                                } else {
                                    theme::BG_SURFACE_ALT
                                };
                                let btn = egui::Button::new(
                                    egui::RichText::new(label)
                                        .size(9.5)
                                        .strong()
                                        .color(if led_on {
                                            Color32::WHITE
                                        } else {
                                            theme::TEXT_PRIMARY
                                        }),
                                )
                                .fill(fill)
                                .min_size(Vec2::new(48.0, 25.0))
                                .corner_radius(CornerRadius::same(4));
                                if ui.add(btn).clicked() {
                                    shared.trigger_button_action(btn_id);
                                }
                            }
                        });

                        if let Some(badge) = shared.loop_station.lock().status_badge() {
                            ui.add_space(4.0);
                            let badge_col = if badge.contains("OPNAME") || badge.contains("OVERDUB") {
                                theme::ACCENT_RED_SOFT
                            } else {
                                theme::GOLD_BRIGHT
                            };
                            theme::pill_badge(ui, badge, badge_col);
                        }

                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("◀▶ Cat · Preset +/- · 4D FX · R-klik")
                                .size(8.8)
                                .color(theme::TEXT_MUTED),
                        );
                    },
                );

                // Right main stage: Live Ketten Gold Oscilloscope + 32-Band FFT Spectrum
                let sr = shared
                    .sample_rate
                    .load(std::sync::atomic::Ordering::Relaxed)
                    .max(8000.0);
                widgets::ketten_visualizer(
                    ui,
                    &shared.scope,
                    sr,
                    &mut ui_state.visualizer,
                    Vec2::new(vis_w, inner_h),
                );
            },
        );
    });
    inner.response.rect
}

fn category_accent(cat: SourceCategory) -> Color32 {
    match cat {
        SourceCategory::Keys => theme::GOLD_BRIGHT,
        SourceCategory::Synth => Color32::from_rgb(0xC0, 0x84, 0xFC),
        SourceCategory::BassOrch => theme::ACCENT_GREEN,
        SourceCategory::Doom => theme::ACCENT_RED_SOFT,
        SourceCategory::HardDrums => theme::ACCENT_BLUE,
        SourceCategory::SoundFont => theme::GOLD_PRIMARY,
        SourceCategory::SamplerIo => theme::TEXT_PRIMARY,
    }
}

fn select_source(
    setter: &ParamSetter,
    params: &Arc<KettenParams>,
    shared: &Arc<SharedState>,
    src: SoundSource,
) {
    setter.begin_set_parameter(&params.source);
    setter.set_parameter(&params.source, src);
    setter.end_set_parameter(&params.source);
    shared.set_source_from_gui(src);
}

#[allow(clippy::too_many_arguments)]
fn draw_param_knob_labeled(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    params: &Arc<KettenParams>,
    shared: &Arc<SharedState>,
    target: TargetParam,
    label_override: Option<&str>,
    accent: Color32,
    is_learning: bool,
    focus_4d_color: Option<Color32>,
    diameter: f32,
) {
    let p = params.float_param(target);
    let norm = if shared.bridge.is_controller_active(target) {
        shared.bridge.get_normalized(target)
    } else {
        p.modulated_normalized_value()
    };
    let default_norm = p.default_normalized_value();
    let val_txt = params.format_value_short(target, norm);
    let badge = shared
        .mapping
        .lock()
        .find_for_target(target)
        .map(|m| m.source.badge());
    let display_label = label_override.unwrap_or_else(|| target.label());

    let out = widgets::ketten_knob(
        ui,
        display_label,
        &val_txt,
        norm,
        default_norm,
        badge.as_deref(),
        is_learning,
        focus_4d_color,
        accent,
        diameter,
    );

    if let Some(n) = out.new_norm {
        setter.begin_set_parameter(p);
        setter.set_parameter_normalized(p, n);
        setter.end_set_parameter(p);
        shared.bridge.set_from_host_drag(target, n);
        let short_val = params.format_value_short(target, n);
        shared.a49.show_oled(
            0,
            display_label,
            a49::format_bar_value(n, &short_val),
        );
    }

    if out.learn_clicked {
        shared.learn.lock().start_single(target);
        shared.a49.set_learn_hold(true);
        shared
            .a49
            .show_oled(0, format!("LEARN {display_label}"), "Draai knop...");
    }

    if out.stop_learn_clicked {
        shared.learn.lock().stop();
        shared.a49.set_learn_hold(false);
        shared.a49.show_oled(0, "KETTEN", "Learn gestopt");
    }

    if out.unmap_clicked {
        let mut cfg = shared.mapping.lock();
        cfg.unmap_target(target);
        *params.mapping_json.lock() = cfg.to_json();
        shared.a49.show_oled(0, "ONTKOPPELD", display_label);
    }
}

fn toggle_bool_param(setter: &ParamSetter, param: &nih_plug::params::BoolParam) {
    let next = !param.value();
    setter.begin_set_parameter(param);
    setter.set_parameter(param, next);
    setter.end_set_parameter(param);
}

fn file_stem(path: &PathBuf) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visualizer_frame_fits_strictly_within_viewport() {
        let params = Arc::new(KettenParams::default());
        let shared = Arc::new(SharedState::new(&params.mapping_json.lock().clone(), &params));
        let a49_status = shared.a49.status_snapshot();

        for (w, h) in [(1080.0_f32, 680.0_f32), (1080.0_f32, 770.0_f32)] {
            let ctx = egui::Context::default();
            theme::apply_ketten_theme(&ctx);
            let mut ui_state = GuiState::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(w, h));
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut vis_rect = egui::Rect::NOTHING;
            let _ = ctx.run(raw, |ctx| {
                let content_w = (screen.width() - 20.0).max(600.0);
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(theme::BG_DARK)
                            .inner_margin(egui::Margin::same(10)),
                    )
                    .show(ctx, |ui| {
                        ui.set_max_width(content_w);
                        // Simulate Header + Toast + 2x8 Instrument Card + FX Rack vertical occupancy
                        ui.allocate_space(Vec2::new(content_w, 56.0));
                        ui.add_space(6.0);
                        ui.allocate_space(Vec2::new(content_w, 18.0));
                        ui.allocate_space(Vec2::new(content_w, 202.0));
                        ui.add_space(6.0);
                        ui.allocate_space(Vec2::new(content_w, 188.0));
                        ui.add_space(6.0);
                        vis_rect =
                            draw_visualizer_stage(ui, &shared, &mut ui_state, &a49_status, screen);
                    });
            });
            assert!(
                vis_rect.right() <= screen.right() - 8.0,
                "Visualizer right edge {} exceeds viewport {} on {w}x{h}",
                vis_rect.right(),
                screen.right() - 8.0
            );
            assert!(
                vis_rect.bottom() <= screen.bottom() - 8.0,
                "Visualizer bottom edge {} exceeds viewport {} on {w}x{h}",
                vis_rect.bottom(),
                screen.bottom() - 8.0
            );
            assert!(
                vis_rect.height() >= 110.0,
                "Visualizer height {} too small on {w}x{h}",
                vis_rect.height()
            );
        }
    }
}
