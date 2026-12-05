use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Stroke, Style, Visuals};

pub const BG_OLED: Color32 = Color32::from_rgb(9, 11, 16);
pub const BG_SURFACE: Color32 = Color32::from_rgb(17, 21, 31);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(26, 32, 46);
pub const BG_ACTIVE: Color32 = Color32::from_rgb(20, 42, 38);

pub const ACCENT: Color32 = Color32::from_rgb(16, 185, 129);
pub const ACCENT_BRIGHT: Color32 = Color32::from_rgb(52, 211, 153);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(16, 185, 129);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(243, 244, 246);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(156, 163, 175);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(107, 114, 128);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 46, 66);
pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);

pub fn apply_theme(ctx: &egui::Context) {
    load_system_fallback_fonts(ctx);

    let mut style = Style::default();
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_OLED;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_OLED;
    visuals.faint_bg_color = BG_SURFACE;

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(12);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(34, 42, 60);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(12);

    visuals.widgets.active.bg_fill = Color32::from_rgb(20, 60, 50);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, ACCENT_BRIGHT);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_BRIGHT);
    visuals.widgets.active.corner_radius = CornerRadius::same(12);

    visuals.selection.bg_fill = ACCENT_DIM;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_BRIGHT);

    style.visuals = visuals;

    // Touch-friendly spacing & sizing
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 9.0);
    style.spacing.interact_size = egui::vec2(44.0, 40.0);
    style.spacing.slider_width = 220.0;
    style.spacing.scroll.bar_width = 6.0;

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(12))
}

fn load_system_fallback_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let candidates = [
        "/system/fonts/NotoSansArabic-Regular.ttf",
        "/system/fonts/NotoNaskhArabic-Regular.ttf",
        "/system/fonts/NotoSans-Regular.ttf",
        "/system/fonts/Roboto-Regular.ttf",
        "/system/fonts/DroidSansFallback.ttf",
    ];

    let mut loaded_any = false;
    for (i, path) in candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let name = format!("sys_font_{i}");
            fonts
                .font_data
                .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.push(name);
            }
            loaded_any = true;
        }
    }

    if loaded_any {
        ctx.set_fonts(fonts);
    }
}
