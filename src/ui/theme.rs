use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Stroke, Style, Visuals,
};

pub const BG_OLED: Color32 = Color32::from_rgb(7, 9, 15);
pub const BG_SURFACE: Color32 = Color32::from_rgb(15, 19, 30);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(23, 29, 44);
pub const BG_GLASS: Color32 = Color32::from_rgb(18, 24, 38);
pub const BG_ACTIVE_ROW: Color32 = Color32::from_rgb(15, 38, 35);

pub const ACCENT: Color32 = Color32::from_rgb(16, 185, 129);
pub const ACCENT_BRIGHT: Color32 = Color32::from_rgb(52, 211, 153);
pub const ACCENT_GLOW: Color32 = Color32::from_rgba_premultiplied(16, 185, 129, 38);
pub const CYAN_GLOW: Color32 = Color32::from_rgb(34, 211, 238);

pub const GOLD_HIRES: Color32 = Color32::from_rgb(245, 185, 66);
pub const GOLD_HIRES_BG: Color32 = Color32::from_rgb(46, 36, 14);
pub const LOSSLESS_BG: Color32 = Color32::from_rgb(12, 42, 34);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 246, 250);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(100, 116, 139);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(34, 43, 64);
pub const BORDER_GLOW: Color32 = Color32::from_rgb(28, 94, 78);
pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);

const ART_PALETTE: [(Color32, Color32); 6] = [
    (Color32::from_rgb(16, 185, 129), Color32::from_rgb(6, 95, 70)),
    (Color32::from_rgb(56, 189, 248), Color32::from_rgb(12, 74, 110)),
    (Color32::from_rgb(168, 85, 247), Color32::from_rgb(88, 28, 135)),
    (Color32::from_rgb(244, 114, 182), Color32::from_rgb(131, 24, 67)),
    (Color32::from_rgb(251, 146, 60), Color32::from_rgb(124, 45, 18)),
    (Color32::from_rgb(45, 212, 191), Color32::from_rgb(19, 78, 74)),
];

pub fn track_accent_pair(seed_text: &str) -> (Color32, Color32) {
    let mut hash: u32 = 2166136261;
    for b in seed_text.bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    ART_PALETTE[(hash as usize) % ART_PALETTE.len()]
}

pub fn apply_theme(ctx: &egui::Context) {
    load_system_fallback_fonts(ctx);

    let mut style = Style::default();
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_OLED;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_ELEVATED;
    visuals.faint_bg_color = BG_SURFACE;

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(12);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(14);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(30, 39, 58);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(14);

    visuals.widgets.active.bg_fill = Color32::from_rgb(18, 56, 48);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, ACCENT_BRIGHT);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_BRIGHT);
    visuals.widgets.active.corner_radius = CornerRadius::same(14);

    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_BRIGHT);

    style.visuals = visuals;

    // Touch-friendly spacing & sizing
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    style.spacing.interact_size = egui::vec2(44.0, 42.0);
    style.spacing.slider_width = 200.0;
    style.spacing.scroll.bar_width = 4.0;

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(14))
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
