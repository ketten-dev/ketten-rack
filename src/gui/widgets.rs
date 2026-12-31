use crate::gui::theme;
use nih_plug_egui::egui::{self, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Exact vector reproduction of the ketten.nl `<svg viewBox="190 80 420 140">` `#ketten-pinda` chain logo.
pub fn draw_ketten_logo(ui: &mut egui::Ui, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();

    // Subtle ketten.nl horizontal fade mask (`ketten-vervaging` in pre-scale group coordinates)
    let mask_alpha = |gx: f32| -> f32 {
        if gx <= -76.0 || gx >= 226.0 {
            0.0
        } else if gx < -6.0 {
            (gx + 76.0) / 70.0
        } else if gx > 156.0 {
            (226.0 - gx) / 70.0
        } else {
            1.0
        }
    };

    // Preserve exact 3:1 aspect ratio of viewBox="190 80 420 140"
    let vb_w = 420.0_f32;
    let vb_h = 140.0_f32;
    let fit = (rect.width() / vb_w).min(rect.height() / vb_h);
    let draw_w = vb_w * fit;
    let draw_h = vb_h * fit;
    let origin = Pos2::new(
        rect.center().x - draw_w * 0.5,
        rect.center().y - draw_h * 0.5,
    );

    let to_screen = |gx: f32, gy: f32| -> Pos2 {
        let sx = 400.0 + (gx - 75.0) * 1.6;
        let sy = 150.0 + (gy - 50.0) * 1.6;
        Pos2::new(origin.x + (sx - 190.0) * fit, origin.y + (sy - 80.0) * fit)
    };

    let gold_rgba = |alpha: f32| -> Color32 {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color32::from_rgba_unmultiplied(
            theme::GOLD_PRIMARY.r(),
            theme::GOLD_PRIMARY.g(),
            theme::GOLD_PRIMARY.b(),
            a,
        )
    };

    let cubic = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32| {
        let u = 1.0 - t;
        let x = u * u * u * p0.0
            + 3.0 * u * u * t * p1.0
            + 3.0 * u * t * t * p2.0
            + t * t * t * p3.0;
        let y = u * u * u * p0.1
            + 3.0 * u * u * t * p1.1
            + 3.0 * u * t * t * p2.1
            + t * t * t * p3.1;
        (x, y)
    };

    // Sample the exact `#ketten-pinda` closed outline once in local link coordinates
    let mut local_outline: Vec<(f32, f32)> = Vec::with_capacity(96);
    // Left semicircle: center (30,50), r=35, -PI/2 -> -3*PI/2
    for i in 0..=16 {
        let a = -PI * 0.5 - (i as f32 / 16.0) * PI;
        local_outline.push((30.0 + a.cos() * 35.0, 50.0 + a.sin() * 35.0));
    }
    // Bottom waist Béziers
    for i in 1..=12 {
        local_outline.push(cubic((30.0, 85.0), (50.0, 85.0), (55.0, 70.0), (75.0, 70.0), i as f32 / 12.0));
    }
    for i in 1..=12 {
        local_outline.push(cubic((75.0, 70.0), (95.0, 70.0), (100.0, 85.0), (120.0, 85.0), i as f32 / 12.0));
    }
    // Right semicircle: center (120,50), r=35, +PI/2 -> -PI/2
    for i in 1..=16 {
        let a = PI * 0.5 - (i as f32 / 16.0) * PI;
        local_outline.push((120.0 + a.cos() * 35.0, 50.0 + a.sin() * 35.0));
    }
    // Top waist Béziers
    for i in 1..=12 {
        local_outline.push(cubic((120.0, 15.0), (100.0, 15.0), (95.0, 30.0), (75.0, 30.0), i as f32 / 12.0));
    }
    for i in 1..=12 {
        local_outline.push(cubic((75.0, 30.0), (55.0, 30.0), (50.0, 15.0), (30.0, 15.0), i as f32 / 12.0));
    }

    let draw_pinda_link = |tx: f32, ty: f32, link_scale: f32, ox: f32, oy: f32, base_opacity: f32| {
        let xform = |lx: f32, ly: f32| -> (f32, f32) {
            ((lx - ox) * link_scale + tx, (ly - oy) * link_scale + ty)
        };
        let stroke_scale = 1.6 * fit * link_scale;
        let outline_w = (4.5 * stroke_scale).max(1.0);
        let ring_w = (5.0 * stroke_scale).max(1.0);

        // Outer peanut link contour with smooth horizontal fade mask
        for win in local_outline.windows(2) {
            let g0 = xform(win[0].0, win[0].1);
            let g1 = xform(win[1].0, win[1].1);
            let a = mask_alpha(0.5 * (g0.0 + g1.0)) * base_opacity;
            if a > 0.01 {
                p.line_segment(
                    [to_screen(g0.0, g0.1), to_screen(g1.0, g1.1)],
                    Stroke::new(outline_w, gold_rgba(a)),
                );
            }
        }

        // Two rollers (outer ring r=16 + inner solid pin r=7)
        for cx in [30.0_f32, 120.0_f32] {
            let segs = 24usize;
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * TAU;
                let a1 = ((i + 1) as f32 / segs as f32) * TAU;
                let g0 = xform(cx + a0.cos() * 16.0, 50.0 + a0.sin() * 16.0);
                let g1 = xform(cx + a1.cos() * 16.0, 50.0 + a1.sin() * 16.0);
                let a = mask_alpha(0.5 * (g0.0 + g1.0)) * base_opacity;
                if a > 0.01 {
                    p.line_segment(
                        [to_screen(g0.0, g0.1), to_screen(g1.0, g1.1)],
                        Stroke::new(ring_w, gold_rgba(a)),
                    );
                }
            }
            let gc = xform(cx, 50.0);
            let pin_a = mask_alpha(gc.0) * base_opacity;
            if pin_a > 0.01 {
                p.circle_filled(to_screen(gc.0, gc.1), (7.0 * stroke_scale).max(1.0), gold_rgba(pin_a));
            }
        }
    };

    // Back-to-front matching ketten.nl header SVG: left side link, right side link, center link
    draw_pinda_link(-42.0, 50.0, 0.8, 30.0, 50.0, 0.6);
    draw_pinda_link(120.0, 50.0, 0.8, 30.0, 50.0, 0.6);
    draw_pinda_link(0.0, 0.0, 1.0, 0.0, 0.0, 1.0);
    response
}

pub struct KnobOutcome {
    pub new_norm: Option<f32>,
    pub learn_clicked: bool,
    pub stop_learn_clicked: bool,
    pub unmap_clicked: bool,
}

/// Custom rotary Ketten Gold knob with MIDI/A49 badge, 4D focus ring, and right-click Learn context menu.
#[allow(clippy::too_many_arguments)]
pub fn ketten_knob(
    ui: &mut egui::Ui,
    label: &str,
    value_text: &str,
    norm: f32,
    default_norm: f32,
    badge: Option<&str>,
    is_learning: bool,
    focus_4d_color: Option<Color32>,
    accent: Color32,
    diameter: f32,
) -> KnobOutcome {
    let mut new_norm = None;
    let mut learn_clicked = false;
    let mut stop_learn_clicked = false;
    let mut unmap_clicked = false;

    ui.vertical(|ui| {
        ui.set_width(diameter + 20.0);
        ui.spacing_mut().item_spacing.y = 1.5;
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            // Top micro label
            let label_col = focus_4d_color.unwrap_or(theme::TEXT_MUTED);
            let label_rt = egui::RichText::new(label).size(9.5).color(label_col);
            ui.label(if focus_4d_color.is_some() {
                label_rt.strong()
            } else {
                label_rt
            });

            // Knob canvas
            let (rect, response) =
                ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());

            if response.double_clicked() {
                new_norm = Some(default_norm.clamp(0.0, 1.0));
            } else if response.dragged() {
                let speed = if ui.input(|i| i.modifiers.shift) {
                    0.002
                } else {
                    0.006
                };
                let delta = -response.drag_delta().y * speed;
                if delta.abs() > 0.0 {
                    new_norm = Some((norm + delta).clamp(0.0, 1.0));
                }
            }

            let center = rect.center();
            let radius = diameter * 0.41;
            let p = ui.painter();

            // Unmistakable outer glowing focus ring when targeted by the 4D encoder
            if let Some(fc) = focus_4d_color {
                p.circle_filled(
                    center,
                    radius + 7.0,
                    Color32::from_rgba_unmultiplied(fc.r(), fc.g(), fc.b(), 32),
                );
                p.circle_stroke(center, radius + 6.5, Stroke::new(2.2_f32, fc));
            }

            // Background dial track
            let start_angle = 135.0_f32.to_radians();
            let sweep = 270.0_f32.to_radians();
            let val_angle = start_angle + norm.clamp(0.0, 1.0) * sweep;

            let bg_ring = Stroke::new(3.0_f32, Color32::from_rgb(0x2F, 0x24, 0x1B));
            draw_arc(p, center, radius + 3.0, start_angle, start_angle + sweep, 28, bg_ring);

            // Active gold / focus arc
            let active_col = if is_learning {
                theme::ACCENT_RED_SOFT
            } else if let Some(fc) = focus_4d_color {
                fc
            } else {
                accent
            };
            let fg_ring = Stroke::new(3.2_f32, active_col);
            draw_arc(p, center, radius + 3.0, start_angle, val_angle, 28, fg_ring);

            // Inner metallic knob body
            p.circle_filled(center, radius - 1.5, theme::BG_SLATE);
            p.circle_stroke(
                center,
                radius - 1.5,
                Stroke::new(
                    if focus_4d_color.is_some() { 1.8_f32 } else { 1.2_f32 },
                    if is_learning {
                        theme::ACCENT_RED_SOFT
                    } else if let Some(fc) = focus_4d_color {
                        fc
                    } else if response.hovered() || response.dragged() {
                        theme::GOLD_BRIGHT
                    } else {
                        theme::BORDER_BRONZE
                    },
                ),
            );

            // Pointer notch
            let tip = Pos2::new(
                center.x + val_angle.cos() * (radius - 3.5),
                center.y + val_angle.sin() * (radius - 3.5),
            );
            let inner = Pos2::new(
                center.x + val_angle.cos() * (radius * 0.35),
                center.y + val_angle.sin() * (radius * 0.35),
            );
            p.line_segment([inner, tip], Stroke::new(2.0_f32, theme::GOLD_BRIGHT));

            // Value readout
            ui.label(
                egui::RichText::new(value_text)
                    .size(9.5)
                    .monospace()
                    .color(focus_4d_color.unwrap_or(theme::TEXT_PRIMARY)),
            );

            // Compact mapping badge (or active Learn badge)
            if is_learning || badge.is_some() {
                let (b_text, b_col) = if is_learning {
                    ("LEARN...", theme::ACCENT_RED_SOFT)
                } else {
                    (badge.unwrap_or(""), theme::GOLD_PRIMARY)
                };
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(b_col.r(), b_col.g(), b_col.b(), 30))
                    .stroke(Stroke::new(0.8_f32, b_col))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(3, 1))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(b_text).size(8.5).monospace().color(b_col));
                    });
            }

            // Right-click context menu & tooltip on the knob dial
            response
                .on_hover_text("Rechtermuisknop: Learn / wissen · Dubbelklik: reset · Shift+sleep: fijn")
                .context_menu(|ui| {
                    ui.label(
                        egui::RichText::new(label)
                            .strong()
                            .color(theme::GOLD_PRIMARY),
                    );
                    ui.separator();
                    if is_learning {
                        if ui.button("Stop Learn").clicked() {
                            stop_learn_clicked = true;
                            ui.close_menu();
                        }
                    } else if ui.button("Learn (koppel knop)").clicked() {
                        learn_clicked = true;
                        ui.close_menu();
                    }
                    if let Some(b) = badge {
                        if ui.button(format!("Koppeling wissen ({b})")).clicked() {
                            unmap_clicked = true;
                            ui.close_menu();
                        }
                    }
                    if ui.button("Reset naar standaard").clicked() {
                        new_norm = Some(default_norm.clamp(0.0, 1.0));
                        ui.close_menu();
                    }
                });
        });
    });

    KnobOutcome {
        new_norm,
        learn_clicked,
        stop_learn_clicked,
        unmap_clicked,
    }
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start: f32,
    end: f32,
    segments: usize,
    stroke: Stroke,
) {
    if (end - start).abs() < 0.001 {
        return;
    }
    let pts: Vec<Pos2> = (0..=segments)
        .map(|i| {
            let t = i as f32 / segments as f32;
            let a = start + (end - start) * t;
            Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect();
    painter.add(egui::Shape::line(pts, stroke));
}

/// LED bypass toggle used in FX card headers.
pub fn led_toggle(ui: &mut egui::Ui, label: &str, active: bool, accent: Color32) -> bool {
    let mut clicked = false;
    let color = if active { accent } else { theme::TEXT_MUTED };
    ui.horizontal(|ui| {
        let (dot_rect, dot_resp) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::click());
        let p = ui.painter();
        if active {
            p.circle_filled(
                dot_rect.center(),
                5.5,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 65),
            );
        }
        p.circle_filled(
            dot_rect.center(),
            3.6,
            if active { accent } else { Color32::from_rgb(0x3A, 0x2E, 0x25) },
        );
        let text_resp = ui.add(
            egui::Label::new(egui::RichText::new(label).size(11.5).strong().color(color))
                .sense(Sense::click()),
        );
        if dot_resp.clicked() || text_resp.clicked() {
            clicked = true;
        }
    });
    clicked
}

/// Compact vertical stereo peak meter with Ketten gold → red gradient.
pub fn peak_meter(ui: &mut egui::Ui, level_l: f32, level_r: f32) {
    let size = Vec2::new(22.0, 26.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), theme::BG_DARK);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, theme::BORDER_BRONZE),
        StrokeKind::Inside,
    );

    let bar_w = (rect.width() - 8.0) * 0.5;
    for (i, lvl) in [level_l, level_r].into_iter().enumerate() {
        let norm = lvl.clamp(0.0, 1.0);
        let x0 = rect.left() + 3.0 + i as f32 * (bar_w + 2.0);
        let max_h = rect.height() - 6.0;
        let h = max_h * norm;
        let y_bot = rect.bottom() - 3.0;
        let bar_rect = Rect::from_min_max(Pos2::new(x0, y_bot - h), Pos2::new(x0 + bar_w, y_bot));
        let col = if norm > 0.88 {
            theme::ACCENT_RED_SOFT
        } else if norm > 0.65 {
            theme::GOLD_BRIGHT
        } else {
            theme::GOLD_PRIMARY
        };
        p.rect_filled(bar_rect, CornerRadius::same(2), col);
    }

    let _ = PI;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualizerMode {
    Both,
    Scope,
    Spectrum,
}

impl VisualizerMode {
    pub fn next(self) -> Self {
        match self {
            Self::Both => Self::Scope,
            Self::Scope => Self::Spectrum,
            Self::Spectrum => Self::Both,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Both => "SCOPE + FFT",
            Self::Scope => "OSCILLOSCOPE",
            Self::Spectrum => "SPECTRUM",
        }
    }
}

pub const VIS_FFT_SIZE: usize = 512;
pub const VIS_BANDS: usize = 32;

pub struct VisualizerState {
    fft: Arc<dyn Fft<f32>>,
    bands: [f32; VIS_BANDS],
    peaks: [f32; VIS_BANDS],
    scratch_fft: Vec<Complex<f32>>,
    scope_buf: [f32; crate::SCOPE_LEN],
    pub mode: VisualizerMode,
    idle_phase: f32,
}

impl Default for VisualizerState {
    fn default() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(VIS_FFT_SIZE);
        Self {
            fft,
            bands: [0.0; VIS_BANDS],
            peaks: [0.0; VIS_BANDS],
            scratch_fft: vec![Complex::new(0.0, 0.0); VIS_FFT_SIZE],
            scope_buf: [0.0; crate::SCOPE_LEN],
            mode: VisualizerMode::Both,
            idle_phase: 0.0,
        }
    }
}

/// Real-time Ketten Obsidian & Gold Oscilloscope + 32-band FFT Spectrum Analyzer.
/// Click anywhere inside to cycle `SCOPE + FFT` -> `OSCILLOSCOPE` -> `SPECTRUM`.
pub fn ketten_visualizer(
    ui: &mut egui::Ui,
    scope: &crate::ScopeBuffer,
    sample_rate: f32,
    state: &mut VisualizerState,
    size: Vec2,
) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        state.mode = state.mode.next();
    }
    let response = response.on_hover_text("Klik om weergave te wisselen (Scope + FFT / Oscilloscope / Spectrum)");
    let _ = response;

    scope.read_ordered(&mut state.scope_buf);
    state.idle_phase = (state.idle_phase + 0.065) % TAU;

    // Signal energy (RMS) over latest 512 samples
    let tail = &state.scope_buf[(crate::SCOPE_LEN - VIS_FFT_SIZE)..];
    let rms = (tail.iter().map(|s| s * s).sum::<f32>() / VIS_FFT_SIZE as f32).sqrt();

    // Compute Hann-windowed 512-point FFT -> 32 logarithmic bands (40 Hz .. 16 kHz)
    let sr = sample_rate.max(8000.0);
    for i in 0..VIS_FFT_SIZE {
        let w = 0.5 - 0.5 * (TAU * i as f32 / (VIS_FFT_SIZE - 1) as f32).cos();
        state.scratch_fft[i] = Complex::new(tail[i] * w, 0.0);
    }
    state.fft.process(&mut state.scratch_fft);

    let f_min = 40.0_f32;
    let f_max = (16_000.0_f32).min(sr * 0.45);
    let nyq_bins = VIS_FFT_SIZE / 2;
    for b in 0..VIS_BANDS {
        let t0 = b as f32 / VIS_BANDS as f32;
        let t1 = (b + 1) as f32 / VIS_BANDS as f32;
        let hz0 = f_min * (f_max / f_min).powf(t0);
        let hz1 = f_min * (f_max / f_min).powf(t1);
        let i0 = ((hz0 / sr) * VIS_FFT_SIZE as f32).floor().clamp(1.0, (nyq_bins - 1) as f32) as usize;
        let i1 = ((hz1 / sr) * VIS_FFT_SIZE as f32).ceil().clamp(i0 as f32 + 1.0, nyq_bins as f32) as usize;

        let mut mag = 0.0_f32;
        for bin in i0..i1 {
            mag = mag.max(state.scratch_fft[bin].norm());
        }
        let db = 20.0 * (mag / (VIS_FFT_SIZE as f32 * 0.25)).max(1e-5).log10();
        let target = ((db + 58.0) / 56.0).clamp(0.0, 1.0);

        // Fast attack, silky studio release
        if target > state.bands[b] {
            state.bands[b] += 0.48 * (target - state.bands[b]);
        } else {
            state.bands[b] *= 0.84;
            if state.bands[b] < 0.004 {
                state.bands[b] = 0.0;
            }
        }
        if state.bands[b] > state.peaks[b] {
            state.peaks[b] = state.bands[b];
        } else {
            state.peaks[b] = (state.peaks[b] - 0.012).max(0.0);
        }
    }

    let p = ui.painter();
    let bg = Color32::from_rgb(0x07, 0x06, 0x05);
    p.rect_filled(rect, CornerRadius::same(8), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, theme::BORDER_BRONZE),
        StrokeKind::Inside,
    );

    // Subtle studio grid lines
    let grid_col = Color32::from_rgba_unmultiplied(0x4A, 0x35, 0x25, 65);
    let inner = rect.shrink2(Vec2::new(10.0, 8.0));
    for frac in [0.25_f32, 0.5, 0.75] {
        let y = inner.top() + inner.height() * frac;
        let col = if (frac - 0.5).abs() < 0.01 {
            Color32::from_rgba_unmultiplied(0xD4, 0xAF, 0x37, 45)
        } else {
            grid_col
        };
        p.line_segment([Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(1.0_f32, col));
    }
    for i in 1..8 {
        let x = inner.left() + inner.width() * (i as f32 / 8.0);
        p.line_segment([Pos2::new(x, inner.top()), Pos2::new(x, inner.bottom())], Stroke::new(1.0_f32, grid_col));
    }

    // 1. 32-Band FFT Spectrum Bars
    if matches!(state.mode, VisualizerMode::Both | VisualizerMode::Spectrum) {
        let slot_w = inner.width() / VIS_BANDS as f32;
        let bar_w = (slot_w - 3.0).max(2.0);
        let alpha_scale: f32 = if state.mode == VisualizerMode::Both { 0.48 } else { 0.92 };

        for b in 0..VIS_BANDS {
            let v = state.bands[b];
            let x0 = inner.left() + b as f32 * slot_w + 1.5;
            if v > 0.005 {
                let h = (inner.height() - 6.0) * v;
                let y_top = inner.bottom() - h;
                let col = if v > 0.85 {
                    theme::ACCENT_RED_SOFT
                } else if v > 0.55 {
                    theme::GOLD_BRIGHT
                } else {
                    theme::GOLD_PRIMARY
                };
                let bar_col = Color32::from_rgba_unmultiplied(
                    col.r(),
                    col.g(),
                    col.b(),
                    (255.0 * alpha_scale) as u8,
                );
                let br = Rect::from_min_max(Pos2::new(x0, y_top), Pos2::new(x0 + bar_w, inner.bottom()));
                p.rect_filled(br, CornerRadius::same(2), bar_col);
            }

            let pk = state.peaks[b];
            if pk > 0.015 {
                let py = inner.bottom() - (inner.height() - 6.0) * pk;
                let cap_col = Color32::from_rgba_unmultiplied(
                    theme::GOLD_BRIGHT.r(),
                    theme::GOLD_BRIGHT.g(),
                    theme::GOLD_BRIGHT.b(),
                    (230.0 * alpha_scale.max(0.65)) as u8,
                );
                p.line_segment(
                    [Pos2::new(x0, py), Pos2::new(x0 + bar_w, py)],
                    Stroke::new(2.0_f32, cap_col),
                );
            }
        }
    }

    // 2. Oscilloscope Waveform (rising zero-crossing trigger + ambient idle gold wave)
    if matches!(state.mode, VisualizerMode::Both | VisualizerMode::Scope) {
        let cy = inner.center().y;
        let max_amp_px = inner.height() * 0.44;
        let n_pts = 180usize;

        let pts: Vec<Pos2> = if rms < 0.0012 {
            // Calm breathing gold shimmer while idle
            (0..n_pts)
                .map(|i| {
                    let t = i as f32 / (n_pts - 1) as f32;
                    let env = (t * PI).sin();
                    let w1 = (t * TAU * 2.0 + state.idle_phase).sin();
                    let w2 = (t * TAU * 4.0 - state.idle_phase * 0.6).sin() * 0.3;
                    let y = cy + (w1 + w2) * 3.5 * env;
                    Pos2::new(inner.left() + t * inner.width(), y)
                })
                .collect()
        } else {
            let mut trig = 0usize;
            for i in 1..(crate::SCOPE_LEN / 2) {
                if state.scope_buf[i - 1] <= 0.0 && state.scope_buf[i] > 0.0 {
                    trig = i;
                    break;
                }
            }
            let span = (crate::SCOPE_LEN / 2).min(crate::SCOPE_LEN - trig);
            (0..n_pts)
                .map(|i| {
                    let t = i as f32 / (n_pts - 1) as f32;
                    let s_idx = (trig + (t * (span.saturating_sub(1)) as f32) as usize)
                        .min(crate::SCOPE_LEN - 1);
                    let s = state.scope_buf[s_idx].clamp(-1.0, 1.0);
                    Pos2::new(inner.left() + t * inner.width(), cy - s * max_amp_px)
                })
                .collect()
        };

        let glow = Color32::from_rgba_unmultiplied(0xD4, 0xAF, 0x37, if rms < 0.0012 { 38 } else { 72 });
        p.add(egui::Shape::line(pts.clone(), Stroke::new(4.8_f32, glow)));
        let core_col = if rms < 0.0012 {
            Color32::from_rgba_unmultiplied(0xD4, 0xAF, 0x37, 175)
        } else {
            theme::GOLD_BRIGHT
        };
        p.add(egui::Shape::line(pts, Stroke::new(1.8_f32, core_col)));
    }

    // Subtle top-right mode badge
    let mode_text = state.mode.label();
    let badge_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 94.0, rect.top() + 7.0),
        Vec2::new(86.0, 17.0),
    );
    p.rect_filled(
        badge_rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(0x17, 0x12, 0x10, 200),
    );
    p.rect_stroke(
        badge_rect,
        CornerRadius::same(4),
        Stroke::new(0.8_f32, theme::BORDER_BRONZE),
        StrokeKind::Inside,
    );
    p.text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        mode_text,
        egui::FontId::monospace(8.8),
        theme::GOLD_PRIMARY,
    );
}
