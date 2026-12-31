use nih_plug_egui::egui::{self, Color32, CornerRadius, Stroke, Visuals};

// Exact brand palette extracted from https://ketten.nl
pub const BG_DARK: Color32 = Color32::from_rgb(0x05, 0x05, 0x05);
pub const BG_SLATE: Color32 = Color32::from_rgb(0x0C, 0x0A, 0x09);
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x17, 0x12, 0x10);
pub const BG_SURFACE_ALT: Color32 = Color32::from_rgb(0x21, 0x1A, 0x16);
pub const BORDER_BRONZE: Color32 = Color32::from_rgb(0x4A, 0x35, 0x25);
pub const GOLD_PRIMARY: Color32 = Color32::from_rgb(0xD4, 0xAF, 0x37);
pub const GOLD_BRIGHT: Color32 = Color32::from_rgb(0xFC, 0xF6, 0xBA);
pub const GOLD_DEEP: Color32 = Color32::from_rgb(0xAA, 0x77, 0x1C);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE5, 0xE5, 0xE5);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xA8, 0xA2, 0x9E);
pub const ACCENT_RED: Color32 = Color32::from_rgb(0xDC, 0x26, 0x26);
pub const ACCENT_RED_SOFT: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x3B, 0x5B, 0xFF);
pub const FOCUS_4D: Color32 = Color32::from_rgb(0x38, 0xEC, 0xFF);
pub const FOCUS_4D_EDIT: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x6D);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const OLED_BG: Color32 = Color32::from_rgb(0x04, 0x09, 0x0E);
pub const OLED_TEXT: Color32 = Color32::from_rgb(0xE2, 0xF1, 0xFF);

pub fn apply_ketten_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = BG_DARK;
    visuals.window_fill = BG_SLATE;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.extreme_bg_color = BG_DARK;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0xD4, 0xAF, 0x37, 70);
    visuals.selection.stroke = Stroke::new(1.0_f32, GOLD_PRIMARY);

    let r = CornerRadius::same(6);
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_BRONZE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = r;

    visuals.widgets.inactive.bg_fill = BG_SURFACE_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_BRONZE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = r;

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x2B, 0x21, 0x1A);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, GOLD_PRIMARY);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, GOLD_BRIGHT);
    visuals.widgets.hovered.corner_radius = r;

    visuals.widgets.active.bg_fill = GOLD_DEEP;
    visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, GOLD_BRIGHT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.4_f32, BG_DARK);
    visuals.widgets.active.corner_radius = r;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    ctx.set_style(style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_BRONZE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
}

pub fn card_frame_active(accent: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.4_f32, accent))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
}

pub fn card_frame_focus(accent: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(2.0_f32, accent))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
}

pub fn pill_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36);
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, color))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(10.0)
                    .strong()
                    .color(color),
            );
        });
}
