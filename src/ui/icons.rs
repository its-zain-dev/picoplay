use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    Ui, Vec2, pos2, vec2,
};

use crate::library::RepeatMode;
use crate::ui::theme;

#[derive(Clone, Copy)]
pub enum IconKind {
    Play,
    Pause,
    Next,
    Prev,
    Shuffle,
    Repeat(RepeatMode),
    ChevronDown,
    Refresh,
}

pub fn circle_icon_button(
    ui: &mut Ui,
    size: f32,
    fill: Color32,
    stroke: Stroke,
    icon_color: Color32,
    icon: IconKind,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let center = rect.center();
        let radius = size * 0.5;
        let active_fill = if response.is_pointer_button_down_on() {
            blend(fill, Color32::WHITE, 0.14)
        } else if response.hovered() {
            blend(fill, Color32::WHITE, 0.06)
        } else {
            fill
        };
        if active_fill.a() > 0 {
            p.circle_filled(center, radius, active_fill);
        }
        if stroke.width > 0.0 {
            p.circle_stroke(center, radius - stroke.width * 0.5, stroke);
        }
        paint_icon(p, center, size * 0.42, icon_color, icon);
    }
    response
}

pub fn paint_icon(p: &Painter, c: Pos2, s: f32, color: Color32, kind: IconKind) {
    let half = s * 0.5;
    match kind {
        IconKind::Play => {
            let offset = s * 0.08;
            let pts = vec![
                pos2(c.x - half * 0.68 + offset, c.y - half * 0.85),
                pos2(c.x - half * 0.68 + offset, c.y + half * 0.85),
                pos2(c.x + half * 0.92 + offset, c.y),
            ];
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        IconKind::Pause => {
            let bar_w = (s * 0.26).max(2.5);
            let bar_h = s * 0.82;
            let gap = s * 0.16;
            let left = Rect::from_center_size(pos2(c.x - gap - bar_w * 0.5, c.y), vec2(bar_w, bar_h));
            let right = Rect::from_center_size(pos2(c.x + gap + bar_w * 0.5, c.y), vec2(bar_w, bar_h));
            let r = CornerRadius::same(2);
            p.rect_filled(left, r, color);
            p.rect_filled(right, r, color);
        }
        IconKind::Next => {
            let pts = vec![
                pos2(c.x - half * 0.8, c.y - half * 0.72),
                pos2(c.x - half * 0.8, c.y + half * 0.72),
                pos2(c.x + half * 0.35, c.y),
            ];
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
            let bar = Rect::from_center_size(
                pos2(c.x + half * 0.62, c.y),
                vec2((s * 0.16).max(2.0), s * 0.72),
            );
            p.rect_filled(bar, CornerRadius::same(1), color);
        }
        IconKind::Prev => {
            let pts = vec![
                pos2(c.x + half * 0.8, c.y - half * 0.72),
                pos2(c.x + half * 0.8, c.y + half * 0.72),
                pos2(c.x - half * 0.35, c.y),
            ];
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
            let bar = Rect::from_center_size(
                pos2(c.x - half * 0.62, c.y),
                vec2((s * 0.16).max(2.0), s * 0.72),
            );
            p.rect_filled(bar, CornerRadius::same(1), color);
        }
        IconKind::Shuffle => {
            let st = Stroke::new((s * 0.11).max(1.8), color);
            // Crossing lines
            p.line_segment(
                [pos2(c.x - half * 0.75, c.y + half * 0.45), pos2(c.x + half * 0.72, c.y - half * 0.45)],
                st,
            );
            p.line_segment(
                [pos2(c.x - half * 0.75, c.y - half * 0.45), pos2(c.x + half * 0.72, c.y + half * 0.45)],
                st,
            );
            // Arrowheads
            let a = s * 0.2;
            p.line_segment([pos2(c.x + half * 0.72, c.y - half * 0.45), pos2(c.x + half * 0.72 - a, c.y - half * 0.45)], st);
            p.line_segment([pos2(c.x + half * 0.72, c.y - half * 0.45), pos2(c.x + half * 0.72, c.y - half * 0.45 + a)], st);
            p.line_segment([pos2(c.x + half * 0.72, c.y + half * 0.45), pos2(c.x + half * 0.72 - a, c.y + half * 0.45)], st);
            p.line_segment([pos2(c.x + half * 0.72, c.y + half * 0.45), pos2(c.x + half * 0.72, c.y + half * 0.45 - a)], st);
        }
        IconKind::Repeat(mode) => {
            let st = Stroke::new((s * 0.11).max(1.8), color);
            let box_r = Rect::from_center_size(c, vec2(s * 0.92, s * 0.62));
            p.rect_stroke(box_r, CornerRadius::same(5), st, egui::StrokeKind::Middle);
            // Top-right arrow tick
            let tr = pos2(box_r.right(), box_r.top() + 2.0);
            p.line_segment([tr, pos2(tr.x - s * 0.2, tr.y - s * 0.14)], st);
            p.line_segment([tr, pos2(tr.x - s * 0.2, tr.y + s * 0.14)], st);
            if mode == RepeatMode::One {
                p.text(
                    c,
                    Align2::CENTER_CENTER,
                    "1",
                    FontId::proportional((s * 0.46).max(9.0)),
                    color,
                );
            }
        }
        IconKind::ChevronDown => {
            let st = Stroke::new((s * 0.13).max(2.0), color);
            p.line_segment(
                [pos2(c.x - half * 0.65, c.y - half * 0.22), pos2(c.x, c.y + half * 0.42)],
                st,
            );
            p.line_segment(
                [pos2(c.x, c.y + half * 0.42), pos2(c.x + half * 0.65, c.y - half * 0.22)],
                st,
            );
        }
        IconKind::Refresh => {
            let st = Stroke::new((s * 0.12).max(1.8), color);
            p.circle_stroke(c, half * 0.66, st);
            let top = pos2(c.x + half * 0.48, c.y - half * 0.48);
            p.line_segment([top, pos2(top.x + s * 0.14, top.y - s * 0.18)], st);
            p.line_segment([top, pos2(top.x - s * 0.18, top.y - s * 0.04)], st);
        }
    }
}

/// Draws a sleek mini artwork tile for track rows or mini-player.
/// When active & playing, animates 3 crisp equalizer bars inside the tile.
pub fn draw_track_badge(
    ui: &mut Ui,
    size: f32,
    initials: &str,
    accent: Color32,
    deep: Color32,
    is_current: bool,
    is_playing: bool,
    time_secs: f64,
    rms: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), deep);
    p.rect_stroke(
        rect,
        CornerRadius::same(11),
        Stroke::new(1.0, if is_current { accent } else { theme::BORDER_SUBTLE }),
        egui::StrokeKind::Inside,
    );

    if is_current && is_playing {
        let energy = (0.35 + rms * 1.9).clamp(0.35, 1.0);
        let bar_w = (size * 0.11).max(3.0);
        let gap = bar_w * 0.75;
        let max_h = size * 0.52;
        let base_y = rect.bottom() - size * 0.22;
        let cx = rect.center().x;

        for (i, phase) in [0.0f64, 2.1, 4.2].iter().enumerate() {
            let wave = ((time_secs * 7.5 + phase).sin() * 0.5 + 0.5) as f32;
            let h = (max_h * (0.28 + 0.72 * wave * energy)).max(4.0);
            let x = cx + (i as f32 - 1.0) * (bar_w + gap);
            let bar = Rect::from_min_max(pos2(x - bar_w * 0.5, base_y - h), pos2(x + bar_w * 0.5, base_y));
            p.rect_filled(bar, CornerRadius::same(2), accent);
        }
    } else {
        p.circle_filled(rect.center(), size * 0.34, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 36));
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            initials,
            FontId::proportional((size * 0.34).max(12.0)),
            if is_current { accent } else { theme::TEXT_PRIMARY },
        );
    }
}

/// Large audio-reactive generative vinyl / orb centerpiece for the Now Playing screen.
pub fn draw_now_playing_orb(
    ui: &mut Ui,
    diameter: f32,
    initials: &str,
    format_label: &str,
    accent: Color32,
    deep: Color32,
    is_playing: bool,
    rms: f32,
    time_secs: f64,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    let c = rect.center();
    let r = diameter * 0.5;
    let energy = if is_playing {
        (rms * 2.2).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Outer ambient glow rings
    let glow_r = r * (0.90 + 0.08 * energy);
    p.circle_filled(
        c,
        glow_r,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), (18.0 + 30.0 * energy) as u8),
    );
    p.circle_stroke(
        c,
        r * 0.94,
        Stroke::new(1.2, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 55)),
    );

    // Main vinyl disc body
    let disc_r = r * 0.78;
    p.circle_filled(c, disc_r, deep);
    p.circle_stroke(c, disc_r, Stroke::new(1.8, accent));

    // Subtle vinyl grooves
    for frac in [0.66, 0.56, 0.46] {
        p.circle_stroke(
            c,
            r * frac,
            Stroke::new(0.8, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
        );
    }

    // Inner core
    let core_r = r * 0.34;
    p.circle_filled(c, core_r, theme::BG_OLED);
    p.circle_stroke(c, core_r, Stroke::new(1.5, accent));

    // Initials + format inside core
    p.text(
        pos2(c.x, c.y - core_r * 0.16),
        Align2::CENTER_CENTER,
        initials,
        FontId::proportional((core_r * 0.68).max(18.0)),
        theme::TEXT_PRIMARY,
    );
    p.text(
        pos2(c.x, c.y + core_r * 0.42),
        Align2::CENTER_CENTER,
        format_label,
        FontId::proportional((core_r * 0.28).max(10.0)),
        accent,
    );

    // 14-bar subtle floating visualizer along bottom edge of disc
    let bars = 14usize;
    let total_w = diameter * 0.52;
    let step = total_w / bars as f32;
    let bar_w = (step * 0.52).max(2.5);
    let base_y = c.y + disc_r * 0.78;
    for i in 0..bars {
        let norm = (i as f32 / (bars - 1) as f32) * 2.0 - 1.0;
        let bell = (1.0 - norm * norm).max(0.15);
        let wave = if is_playing {
            ((time_secs * 6.5 + i as f64 * 0.7).sin() * 0.5 + 0.5) as f32
        } else {
            0.15
        };
        let h = (3.0 + (16.0 * bell * (0.25 + 0.75 * wave) * (0.2 + 0.8 * energy))).min(18.0);
        let x = c.x - total_w * 0.5 + (i as f32 + 0.5) * step;
        let bar = Rect::from_min_max(pos2(x - bar_w * 0.5, base_y - h), pos2(x + bar_w * 0.5, base_y));
        p.rect_filled(bar, CornerRadius::same(2), accent);
    }
}

/// Custom audiophile interactive seek bar with generous touch area, glowing fill, and thumb.
/// Returns `Some(new_secs)` if the user is scrubbing or released a seek.
pub struct SeekBarResult {
    pub dragging_secs: Option<f64>,
    pub committed_secs: Option<f64>,
}

pub fn interactive_seek_bar(
    ui: &mut Ui,
    current_secs: f64,
    total_secs: f64,
    enabled: bool,
    accent: Color32,
) -> SeekBarResult {
    let desired = vec2(ui.available_width(), 34.0);
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired, sense);

    let max_dur = total_secs.max(1.0);
    let mut frac = (current_secs / max_dur).clamp(0.0, 1.0) as f32;
    let mut result = SeekBarResult {
        dragging_secs: None,
        committed_secs: None,
    };

    if enabled {
        if let Some(pos) = response.interact_pointer_pos() {
            let new_frac = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            let new_secs = new_frac as f64 * max_dur;
            if response.dragged() {
                frac = new_frac;
                result.dragging_secs = Some(new_secs);
            } else if response.clicked() {
                frac = new_frac;
                result.committed_secs = Some(new_secs);
            }
        }
        if response.drag_stopped() {
            let pos_x = ui
                .input(|i| i.pointer.interact_pos())
                .map(|p| p.x)
                .unwrap_or(rect.left() + frac * rect.width());
            let new_frac = ((pos_x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            result.committed_secs = Some(new_frac as f64 * max_dur);
        }
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let track_h = 5.0;
        let cy = rect.center().y;
        let track_rect = Rect::from_min_max(
            pos2(rect.left(), cy - track_h * 0.5),
            pos2(rect.right(), cy + track_h * 0.5),
        );
        p.rect_filled(track_rect, CornerRadius::same(3), theme::BG_ELEVATED);

        let fill_x = rect.left() + rect.width() * frac;
        let fill_rect = Rect::from_min_max(
            pos2(rect.left(), cy - track_h * 0.5),
            pos2(fill_x.max(rect.left() + 4.0), cy + track_h * 0.5),
        );
        p.rect_filled(fill_rect, CornerRadius::same(3), accent);

        if enabled {
            let thumb_r = if response.dragged() { 9.0 } else { 7.0 };
            p.circle_filled(
                pos2(fill_x, cy),
                thumb_r + 4.0,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 45),
            );
            p.circle_filled(pos2(fill_x, cy), thumb_r, Color32::WHITE);
        }
    }

    result
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t) as u8,
        (a.g() as f32 * inv + b.g() as f32 * t) as u8,
        (a.b() as f32 * inv + b.b() as f32 * t) as u8,
        a.a(),
    )
}
