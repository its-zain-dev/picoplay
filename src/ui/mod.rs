pub mod icons;
pub mod theme;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use egui::{
    Align, Button, CentralPanel, Color32, CornerRadius, Frame, Layout, Margin, Panel, RichText,
    ScrollArea, Sense, Slider, Stroke, TextEdit, Vec2,
};

use crate::android;
use crate::audio::{AudioEngine, AudioSnapshot, get_or_init_global_engine};
use crate::library::scanner::{ScanEvent, default_scan_roots, scan_directories_async};
use crate::library::{QualityTier, RepeatMode, TrackInfo, format_duration, group_by_folder};
use icons::{IconKind, circle_icon_button, draw_now_playing_orb, draw_track_badge, interactive_seek_bar};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Songs,
    Folders,
    Audio,
}

pub struct PicoPlayApp {
    engine: Arc<AudioEngine>,
    filtered_indices: Vec<usize>,
    selected_folder: Option<String>,
    search_query: String,
    active_tab: ActiveTab,
    show_now_playing: bool,

    scan_rx: Option<Receiver<ScanEvent>>,
    is_scanning: bool,
    has_permission: bool,
    custom_path_input: String,
    extra_roots: Vec<PathBuf>,

    seeking_secs: Option<f64>,
    volume: f32,
    speed: f32,
    started_at: Instant,
    insets_px: (f32, f32),
}

impl PicoPlayApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);

        let engine = get_or_init_global_engine();
        let has_permission = android::has_audio_permission();
        let insets_px = android::system_bar_insets_px();

        let mut app = Self {
            engine,
            filtered_indices: Vec::new(),
            selected_folder: None,
            search_query: String::new(),
            active_tab: ActiveTab::Songs,
            show_now_playing: false,
            scan_rx: None,
            is_scanning: false,
            has_permission,
            custom_path_input: String::new(),
            extra_roots: Vec::new(),
            seeking_secs: None,
            volume: 1.0,
            speed: 1.0,
            started_at: Instant::now(),
            insets_px,
        };

        let existing_count = app
            .engine
            .queue()
            .lock()
            .map(|q| q.tracks.len())
            .unwrap_or(0);

        if existing_count > 0 {
            app.rebuild_filter();
        } else if app.has_permission {
            app.start_scan();
        } else {
            android::request_permissions();
        }

        app
    }

    fn start_scan(&mut self) {
        if let Ok(mut q) = self.engine.queue().lock() {
            q.tracks.clear();
            q.current_index = None;
        }
        self.filtered_indices.clear();

        let (tx, rx) = mpsc::channel();
        let roots = default_scan_roots(&self.extra_roots);
        scan_directories_async(roots, tx);
        self.scan_rx = Some(rx);
        self.is_scanning = true;
    }

    fn poll_scanner(&mut self) {
        let mut finished = false;
        let mut added = false;

        if let Some(ref rx) = self.scan_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    ScanEvent::Batch(batch) => {
                        if let Ok(mut q) = self.engine.queue().lock() {
                            q.tracks.extend(batch);
                        }
                        added = true;
                    }
                    ScanEvent::Finished(_count) => {
                        finished = true;
                    }
                }
            }
        }

        if finished {
            self.is_scanning = false;
            self.scan_rx = None;
            if let Ok(mut q) = self.engine.queue().lock() {
                let current_path = q.current_track().map(|t| t.path);
                q.tracks.sort_by(|a, b| {
                    a.title
                        .to_ascii_lowercase()
                        .cmp(&b.title.to_ascii_lowercase())
                });
                if let Some(cp) = current_path {
                    q.current_index = q.tracks.iter().position(|t| t.path == cp);
                }
            }
            self.rebuild_filter();
        } else if added {
            self.rebuild_filter();
        }
    }

    fn rebuild_filter(&mut self) {
        let q_str = self.search_query.trim().to_ascii_lowercase();
        self.filtered_indices.clear();
        let Ok(queue) = self.engine.queue().lock() else {
            return;
        };
        for (idx, t) in queue.tracks.iter().enumerate() {
            if let Some(ref folder) = self.selected_folder {
                if &t.folder != folder {
                    continue;
                }
            }
            if q_str.is_empty()
                || t.title.to_ascii_lowercase().contains(&q_str)
                || t.artist.to_ascii_lowercase().contains(&q_str)
                || t.album.to_ascii_lowercase().contains(&q_str)
                || t.folder.to_ascii_lowercase().contains(&q_str)
            {
                self.filtered_indices.push(idx);
            }
        }
    }

    fn safe_insets_pt(&self, ctx: &egui::Context) -> (f32, f32) {
        let ppp = ctx.pixels_per_point().max(1.0);
        let top = (self.insets_px.0 / ppp).clamp(0.0, 56.0);
        let bottom = (self.insets_px.1 / ppp).clamp(0.0, 56.0);
        (top, bottom)
    }

    fn quality_pill(ui: &mut egui::Ui, track: &TrackInfo) {
        match track.quality_tier() {
            QualityTier::HiRes => {
                Frame::new()
                    .fill(theme::GOLD_HIRES_BG)
                    .stroke(Stroke::new(0.8, theme::GOLD_HIRES))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("HI-RES")
                                .size(9.5)
                                .strong()
                                .color(theme::GOLD_HIRES),
                        );
                    });
            }
            QualityTier::Lossless => {
                Frame::new()
                    .fill(theme::LOSSLESS_BG)
                    .stroke(Stroke::new(0.8, theme::ACCENT))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("LOSSLESS")
                                .size(9.5)
                                .strong()
                                .color(theme::ACCENT_BRIGHT),
                        );
                    });
            }
            QualityTier::Standard => {
                ui.label(
                    RichText::new(&track.format_label)
                        .size(10.0)
                        .color(theme::TEXT_FAINT),
                );
            }
        }
    }

    fn draw_top_bar(&mut self, ui: &mut egui::Ui, top_inset: f32, total_tracks: usize) {
        Panel::top("picoplay_top_bar")
            .frame(
                Frame::new()
                    .fill(theme::BG_OLED)
                    .inner_margin(Margin {
                        left: 16,
                        right: 16,
                        top: (10.0 + top_inset) as i8,
                        bottom: 8,
                    }),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Brand emblem + title
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("PicoPlay")
                                    .size(24.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                            Frame::new()
                                .fill(theme::LOSSLESS_BG)
                                .stroke(Stroke::new(0.8, theme::BORDER_GLOW))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("HI-RES")
                                            .size(9.5)
                                            .strong()
                                            .color(theme::ACCENT_BRIGHT),
                                    );
                                });
                        });
                        let subtitle = if self.is_scanning {
                            format!("Scanning audio library... ({total_tracks})")
                        } else {
                            format!("{total_tracks} audio tracks")
                        };
                        ui.label(RichText::new(subtitle).size(11.5).color(theme::TEXT_MUTED));
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let scan_resp = circle_icon_button(
                            ui,
                            40.0,
                            theme::BG_ELEVATED,
                            Stroke::new(1.0, theme::BORDER_SUBTLE),
                            if self.is_scanning {
                                theme::ACCENT_BRIGHT
                            } else {
                                theme::TEXT_PRIMARY
                            },
                            IconKind::Refresh,
                        );
                        if scan_resp.clicked() && !self.is_scanning {
                            if android::has_audio_permission() {
                                self.has_permission = true;
                                self.start_scan();
                            } else {
                                android::request_permissions();
                            }
                        }
                    });
                });

                ui.add_space(10.0);

                // Segmented glass tab switcher
                Frame::new()
                    .fill(theme::BG_SURFACE)
                    .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(4))
                    .show(ui, |ui| {
                        let tab_w = ((ui.available_width() - 8.0) / 3.0).max(70.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            self.segmented_tab(ui, ActiveTab::Songs, "Songs", tab_w);
                            self.segmented_tab(ui, ActiveTab::Folders, "Folders", tab_w);
                            self.segmented_tab(ui, ActiveTab::Audio, "Audio", tab_w);
                        });
                    });
            });
    }

    fn segmented_tab(&mut self, ui: &mut egui::Ui, tab: ActiveTab, label: &str, width: f32) {
        let active = self.active_tab == tab;
        let fill = if active {
            theme::ACCENT
        } else {
            Color32::TRANSPARENT
        };
        let text_col = if active {
            theme::BG_OLED
        } else {
            theme::TEXT_MUTED
        };
        let btn = Button::new(RichText::new(label).size(13.5).strong().color(text_col))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(10))
            .min_size(Vec2::new(width, 34.0));
        if ui.add(btn).clicked() {
            self.active_tab = tab;
        }
    }

    fn draw_permission_banner(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Audio & Notification Access")
                        .size(15.5)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Grant audio storage & notification permissions so PicoPlay can scan your music and keep playing in the background.",
                    )
                    .size(12.5)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(8.0);
                let btn = Button::new(
                    RichText::new("Grant Permissions")
                        .strong()
                        .color(theme::BG_OLED),
                )
                .fill(theme::ACCENT)
                .corner_radius(CornerRadius::same(12))
                .min_size(Vec2::new(165.0, 40.0));
                if ui.add(btn).clicked() {
                    android::request_permissions();
                }
            });
        });
        ui.add_space(8.0);
    }

    fn draw_songs_tab(
        &mut self,
        ui: &mut egui::Ui,
        snap: &AudioSnapshot,
        current_index: Option<usize>,
        tracks_snapshot: &[TrackInfo],
        time_secs: f64,
    ) {
        // Pill search bar
        Frame::new()
            .fill(theme::BG_SURFACE)
            .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let clear_w = if self.search_query.is_empty() { 0.0 } else { 32.0 };
                    let search = TextEdit::singleline(&mut self.search_query)
                        .hint_text("Search songs, artists, albums...")
                        .frame(Frame::NONE)
                        .desired_width((ui.available_width() - clear_w).max(80.0));
                    if ui.add(search).changed() {
                        self.rebuild_filter();
                    }
                    if !self.search_query.is_empty() && ui.small_button("×").clicked() {
                        self.search_query.clear();
                        self.rebuild_filter();
                    }
                });
            });

        if let Some(folder) = self.selected_folder.clone() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                Frame::new()
                    .fill(theme::LOSSLESS_BG)
                    .stroke(Stroke::new(0.8, theme::BORDER_GLOW))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Folder: {folder}"))
                                    .size(12.0)
                                    .strong()
                                    .color(theme::ACCENT_BRIGHT),
                            );
                            if ui.small_button("×").clicked() {
                                self.selected_folder = None;
                                self.rebuild_filter();
                            }
                        });
                    });
            });
        }

        ui.add_space(8.0);

        if self.filtered_indices.is_empty() {
            ui.add_space(36.0);
            ui.vertical_centered(|ui| {
                let msg = if self.is_scanning {
                    "Scanning device audio files..."
                } else if !self.has_permission {
                    "Waiting for audio storage permission."
                } else {
                    "No audio tracks found.\nSupports FLAC, ALAC, WAV, AIFF, OPUS, OGG, M4A, AAC, MP3 (videos excluded)."
                };
                ui.label(RichText::new(msg).size(13.5).color(theme::TEXT_MUTED));
            });
            return;
        }

        let row_height = 70.0;
        let total_rows = self.filtered_indices.len();
        let mut clicked_index: Option<usize> = None;

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_height, total_rows, |ui, row_range| {
                for row in row_range {
                    let track_idx = self.filtered_indices[row];
                    let Some(track) = tracks_snapshot.get(track_idx) else {
                        continue;
                    };
                    let is_current = current_index == Some(track_idx);
                    let (art_accent, art_deep) = theme::track_accent_pair(&track.title);

                    let bg = if is_current {
                        theme::BG_ACTIVE_ROW
                    } else {
                        theme::BG_SURFACE
                    };
                    let stroke = if is_current {
                        Stroke::new(1.2, theme::ACCENT)
                    } else {
                        Stroke::new(1.0, theme::BORDER_SUBTLE)
                    };

                    let resp = Frame::new()
                        .fill(bg)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_min_height(48.0);
                            ui.horizontal(|ui| {
                                draw_track_badge(
                                    ui,
                                    44.0,
                                    &track.initials(),
                                    if is_current { theme::ACCENT_BRIGHT } else { art_accent },
                                    art_deep,
                                    is_current,
                                    snap.is_playing,
                                    time_secs,
                                    snap.meter_rms,
                                );

                                ui.add_space(4.0);

                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 78.0).max(80.0));
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&track.title)
                                                .size(14.5)
                                                .strong()
                                                .color(if is_current {
                                                    theme::ACCENT_BRIGHT
                                                } else {
                                                    theme::TEXT_PRIMARY
                                                }),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(track.display_subtitle())
                                                .size(12.0)
                                                .color(theme::TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                });

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.vertical(|ui| {
                                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                            ui.label(
                                                RichText::new(format_duration(track.duration_secs))
                                                    .size(12.0)
                                                    .color(theme::TEXT_MUTED),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                            Self::quality_pill(ui, track);
                                        });
                                    });
                                });
                            });
                        })
                        .response
                        .interact(Sense::click());

                    if resp.clicked() {
                        clicked_index = Some(track_idx);
                    }
                    ui.add_space(4.0);
                }
            });

        if let Some(idx) = clicked_index {
            self.engine.play_index(idx);
        }
    }

    fn draw_folders_tab(&mut self, ui: &mut egui::Ui, tracks_snapshot: &[TrackInfo]) {
        let grouped = group_by_folder(tracks_snapshot);
        if grouped.is_empty() {
            ui.add_space(36.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("No audio folders indexed yet.")
                        .size(14.0)
                        .color(theme::TEXT_MUTED),
                );
            });
            return;
        }

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (folder, indices) in grouped {
                    let (accent, deep) = theme::track_accent_pair(&folder);
                    let resp = theme::card_frame()
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                draw_track_badge(
                                    ui,
                                    38.0,
                                    "DIR",
                                    accent,
                                    deep,
                                    false,
                                    false,
                                    0.0,
                                    0.0,
                                );
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&folder)
                                            .size(15.0)
                                            .strong()
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(format!("{} songs", indices.len()))
                                            .size(12.0)
                                            .color(theme::TEXT_MUTED),
                                    );
                                });
                            });
                        })
                        .response
                        .interact(Sense::click());

                    if resp.clicked() {
                        self.selected_folder = Some(folder);
                        self.active_tab = ActiveTab::Songs;
                        self.rebuild_filter();
                    }
                    ui.add_space(4.0);
                }
            });
    }

    fn draw_audio_tab(&mut self, ui: &mut egui::Ui, snap: &AudioSnapshot, total_tracks: usize) {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Audio Output & Speed")
                            .size(15.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Gain").color(theme::TEXT_MUTED));
                        let mut vol_pct = (self.volume * 100.0).round();
                        ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(100.0);
                        if ui
                            .add(Slider::new(&mut vol_pct, 0.0..=150.0).suffix("%"))
                            .changed()
                        {
                            self.volume = vol_pct / 100.0;
                            self.engine.set_volume(self.volume);
                        }
                    });

                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Speed").color(theme::TEXT_MUTED));
                        for s in [0.75f32, 1.0, 1.25, 1.5] {
                            let active = (self.speed - s).abs() < 0.01;
                            let btn = Button::new(RichText::new(format!("{s}x")).strong().color(
                                if active {
                                    theme::BG_OLED
                                } else {
                                    theme::TEXT_PRIMARY
                                },
                            ))
                            .fill(if active {
                                theme::ACCENT
                            } else {
                                theme::BG_ELEVATED
                            })
                            .corner_radius(CornerRadius::same(10));
                            if ui.add(btn).clicked() {
                                self.speed = s;
                                self.engine.set_speed(s);
                            }
                        }
                    });
                });

                ui.add_space(8.0);

                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Add Custom Music Folder")
                            .size(15.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.custom_path_input)
                                .hint_text("/storage/emulated/0/HiResMusic")
                                .desired_width((ui.available_width() - 78.0).max(100.0)),
                        );
                        let add_btn = Button::new(RichText::new("Add").strong().color(theme::BG_OLED))
                            .fill(theme::ACCENT)
                            .corner_radius(CornerRadius::same(10));
                        if ui.add(add_btn).clicked() {
                            let trimmed = self.custom_path_input.trim();
                            if !trimmed.is_empty() {
                                let p = PathBuf::from(trimmed);
                                if !self.extra_roots.contains(&p) {
                                    self.extra_roots.push(p);
                                }
                                self.custom_path_input.clear();
                                self.start_scan();
                            }
                        }
                    });
                });

                ui.add_space(8.0);

                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Hi-Res Rust Engine Telemetry")
                            .size(15.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    let direct = snap.src_sample_rate > 0
                        && snap.src_sample_rate == snap.device_sample_rate
                        && (snap.speed - 1.0).abs() < 0.01;
                    let path_mode = if direct {
                        "Bit-Transparent Direct (1:1)"
                    } else {
                        "Cubic Hermite Resampler"
                    };

                    for (k, v) in [
                        ("Audio Engine", "Pure Rust Symphonia + Opus + AAudio".to_string()),
                        ("Background", "Foreground MediaService + MediaSession".to_string()),
                        ("Signal Path", path_mode.to_string()),
                        (
                            "Sample Rate",
                            format!(
                                "{} Hz ({}-bit) -> {} Hz DAC",
                                snap.src_sample_rate, snap.src_bits_per_sample, snap.device_sample_rate
                            ),
                        ),
                        (
                            "Ring Buffer",
                            format!("{:.0}% lock-free SPSC", snap.buffer_fill_ratio * 100.0),
                        ),
                        ("Library", format!("{total_tracks} audio-only tracks")),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(k).size(12.5).color(theme::TEXT_FAINT));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(v).size(12.5).color(theme::TEXT_PRIMARY));
                            });
                        });
                    }

                    if let Some(ref err) = snap.last_error {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("Notice: {err}"))
                                .size(12.0)
                                .color(theme::DANGER),
                        );
                    }
                });
            });
    }

    fn draw_mini_player(
        &mut self,
        ui: &mut egui::Ui,
        snap: &AudioSnapshot,
        current_track: Option<&TrackInfo>,
        bottom_inset: f32,
        time_secs: f64,
    ) {
        Panel::bottom("picoplay_mini_player")
            .frame(
                Frame::new()
                    .fill(theme::BG_OLED)
                    .inner_margin(Margin {
                        left: 12,
                        right: 12,
                        top: 4,
                        bottom: (10.0 + bottom_inset) as i8,
                    }),
            )
            .show(ui, |ui| {
                Frame::new()
                    .fill(theme::BG_GLASS)
                    .stroke(Stroke::new(1.0, theme::BORDER_GLOW))
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        // Top slim progress line
                        let total_dur = if snap.duration_secs > 0.0 {
                            snap.duration_secs
                        } else {
                            current_track.map(|t| t.duration_secs).unwrap_or(0.0)
                        };
                        let progress = if total_dur > 0.0 {
                            (snap.position_secs / total_dur).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        let (bar_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 3.0),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(bar_rect, CornerRadius::same(2), theme::BG_ELEVATED);
                        if progress > 0.002 {
                            let mut filled = bar_rect;
                            filled.set_width(bar_rect.width() * progress);
                            ui.painter().rect_filled(filled, CornerRadius::same(2), theme::ACCENT_BRIGHT);
                        }

                        ui.add_space(8.0);

                        ui.horizontal(|ui| {
                            // Left clickable info block -> expands Full Now Playing
                            let info_w = (ui.available_width() - 104.0).max(80.0);
                            let info_resp = ui
                                .allocate_ui_with_layout(
                                    Vec2::new(info_w, 46.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        if let Some(track) = current_track {
                                            let (acc, deep) = theme::track_accent_pair(&track.title);
                                            draw_track_badge(
                                                ui,
                                                42.0,
                                                &track.initials(),
                                                acc,
                                                deep,
                                                true,
                                                snap.is_playing,
                                                time_secs,
                                                snap.meter_rms,
                                            );
                                            ui.add_space(6.0);
                                            ui.vertical(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&track.title)
                                                            .size(14.5)
                                                            .strong()
                                                            .color(theme::TEXT_PRIMARY),
                                                    )
                                                    .truncate(),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(track.display_subtitle())
                                                            .size(11.5)
                                                            .color(theme::TEXT_MUTED),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                        } else {
                                            draw_track_badge(
                                                ui,
                                                42.0,
                                                "PP",
                                                theme::ACCENT,
                                                theme::LOSSLESS_BG,
                                                false,
                                                false,
                                                0.0,
                                                0.0,
                                            );
                                            ui.add_space(6.0);
                                            ui.label(
                                                RichText::new("Tap a song to play")
                                                    .size(14.0)
                                                    .color(theme::TEXT_MUTED),
                                            );
                                        }
                                    },
                                )
                                .response
                                .interact(Sense::click());

                            if info_resp.clicked() && current_track.is_some() {
                                self.show_now_playing = true;
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if circle_icon_button(
                                    ui,
                                    40.0,
                                    theme::BG_ELEVATED,
                                    Stroke::new(1.0, theme::BORDER_SUBTLE),
                                    theme::TEXT_PRIMARY,
                                    IconKind::Next,
                                )
                                .clicked()
                                {
                                    self.engine.play_next(true);
                                }

                                let play_icon = if snap.is_playing {
                                    IconKind::Pause
                                } else {
                                    IconKind::Play
                                };
                                if circle_icon_button(
                                    ui,
                                    44.0,
                                    theme::ACCENT,
                                    Stroke::NONE,
                                    theme::BG_OLED,
                                    play_icon,
                                )
                                .clicked()
                                {
                                    self.engine.toggle_playing();
                                }
                            });
                        });
                    });
            });
    }

    fn draw_now_playing_screen(
        &mut self,
        ui: &mut egui::Ui,
        snap: &AudioSnapshot,
        current_track: Option<&TrackInfo>,
        shuffle: bool,
        repeat: RepeatMode,
        top_inset: f32,
        bottom_inset: f32,
        time_secs: f64,
    ) {
        let Some(track) = current_track else {
            self.show_now_playing = false;
            return;
        };

        let (art_accent, art_deep) = theme::track_accent_pair(&track.title);
        let accent = if track.quality_tier() == QualityTier::HiRes {
            theme::GOLD_HIRES
        } else {
            art_accent
        };

        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_OLED)
                    .inner_margin(Margin {
                        left: 20,
                        right: 20,
                        top: (14.0 + top_inset) as i8,
                        bottom: (16.0 + bottom_inset) as i8,
                    }),
            )
            .show(ui, |ui| {
                // Header row
                ui.horizontal(|ui| {
                    if circle_icon_button(
                        ui,
                        40.0,
                        theme::BG_SURFACE,
                        Stroke::new(1.0, theme::BORDER_SUBTLE),
                        theme::TEXT_PRIMARY,
                        IconKind::ChevronDown,
                    )
                    .clicked()
                    {
                        self.show_now_playing = false;
                    }

                    ui.with_layout(Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                        ui.label(
                            RichText::new("NOW PLAYING")
                                .size(11.5)
                                .strong()
                                .color(theme::TEXT_MUTED),
                        );
                    });
                });

                ui.add_space(16.0);

                // Centerpiece audio-reactive vinyl orb
                let avail_w = ui.available_width();
                let orb_size = (avail_w * 0.66).clamp(180.0, 260.0);
                ui.vertical_centered(|ui| {
                    draw_now_playing_orb(
                        ui,
                        orb_size,
                        &track.initials(),
                        &track.format_label,
                        accent,
                        art_deep,
                        snap.is_playing,
                        snap.meter_rms,
                        time_secs,
                    );

                    ui.add_space(14.0);

                    // Audiophile spec pill
                    Frame::new()
                        .fill(if track.quality_tier() == QualityTier::HiRes {
                            theme::GOLD_HIRES_BG
                        } else {
                            theme::BG_SURFACE
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if track.quality_tier() == QualityTier::HiRes {
                                theme::GOLD_HIRES
                            } else {
                                theme::BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(12, 5))
                        .show(ui, |ui| {
                            let tag = track.quality_tag();
                            let text = if tag.is_empty() {
                                track.spec_badge()
                            } else {
                                format!("{tag}  •  {}", track.spec_badge())
                            };
                            ui.label(
                                RichText::new(text)
                                    .size(11.0)
                                    .strong()
                                    .color(if track.quality_tier() == QualityTier::HiRes {
                                        theme::GOLD_HIRES
                                    } else {
                                        theme::ACCENT_BRIGHT
                                    }),
                            );
                        });

                    ui.add_space(14.0);

                    // Title & Artist
                    ui.add(
                        egui::Label::new(
                            RichText::new(&track.title)
                                .size(22.0)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        )
                        .truncate(),
                    );
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(track.display_subtitle())
                                .size(14.0)
                                .color(theme::TEXT_MUTED),
                        )
                        .truncate(),
                    );
                });

                ui.add_space(18.0);

                // Custom interactive seek bar
                let total_dur = if snap.duration_secs > 0.0 {
                    snap.duration_secs
                } else {
                    track.duration_secs
                };
                let shown_pos = self.seeking_secs.unwrap_or(snap.position_secs);
                let seek_res = interactive_seek_bar(
                    ui,
                    shown_pos,
                    total_dur,
                    total_dur > 0.0,
                    accent,
                );
                if let Some(d) = seek_res.dragging_secs {
                    self.seeking_secs = Some(d);
                }
                if let Some(c) = seek_res.committed_secs {
                    self.engine.seek_to(c);
                    self.seeking_secs = None;
                }

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_duration(shown_pos))
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format_duration(total_dur))
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                    });
                });

                ui.add_space(18.0);

                // Spacious circular transport controls
                ui.horizontal(|ui| {
                    let row_w = 44.0 + 50.0 + 68.0 + 50.0 + 44.0 + 4.0 * 12.0;
                    let pad = ((ui.available_width() - row_w) * 0.5).max(0.0);
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if pad > 0.0 {
                        ui.add_space(pad);
                    }

                    // Shuffle
                    if circle_icon_button(
                        ui,
                        44.0,
                        if shuffle { theme::LOSSLESS_BG } else { Color32::TRANSPARENT },
                        Stroke::new(
                            1.0,
                            if shuffle { theme::ACCENT } else { theme::BORDER_SUBTLE },
                        ),
                        if shuffle { theme::ACCENT_BRIGHT } else { theme::TEXT_MUTED },
                        IconKind::Shuffle,
                    )
                    .clicked()
                    {
                        if let Ok(mut q) = self.engine.queue().lock() {
                            q.shuffle = !q.shuffle;
                        }
                    }

                    // Prev
                    if circle_icon_button(
                        ui,
                        50.0,
                        theme::BG_SURFACE,
                        Stroke::new(1.0, theme::BORDER_SUBTLE),
                        theme::TEXT_PRIMARY,
                        IconKind::Prev,
                    )
                    .clicked()
                    {
                        self.engine.play_prev();
                    }

                    // Hero Play / Pause
                    let play_icon = if snap.is_playing {
                        IconKind::Pause
                    } else {
                        IconKind::Play
                    };
                    if circle_icon_button(
                        ui,
                        68.0,
                        accent,
                        Stroke::NONE,
                        theme::BG_OLED,
                        play_icon,
                    )
                    .clicked()
                    {
                        self.engine.toggle_playing();
                    }

                    // Next
                    if circle_icon_button(
                        ui,
                        50.0,
                        theme::BG_SURFACE,
                        Stroke::new(1.0, theme::BORDER_SUBTLE),
                        theme::TEXT_PRIMARY,
                        IconKind::Next,
                    )
                    .clicked()
                    {
                        self.engine.play_next(true);
                    }

                    // Repeat
                    let rep_active = repeat != RepeatMode::Off;
                    if circle_icon_button(
                        ui,
                        44.0,
                        if rep_active { theme::LOSSLESS_BG } else { Color32::TRANSPARENT },
                        Stroke::new(
                            1.0,
                            if rep_active { theme::ACCENT } else { theme::BORDER_SUBTLE },
                        ),
                        if rep_active { theme::ACCENT_BRIGHT } else { theme::TEXT_MUTED },
                        IconKind::Repeat(repeat),
                    )
                    .clicked()
                    {
                        if let Ok(mut q) = self.engine.queue().lock() {
                            q.repeat = q.repeat.cycle();
                        }
                    }
                });

                ui.add_space(20.0);

                // Compact quick volume & speed card
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Vol").size(12.0).color(theme::TEXT_MUTED));
                        let mut vol_pct = (self.volume * 100.0).round();
                        ui.spacing_mut().slider_width = (ui.available_width() - 150.0).max(80.0);
                        if ui
                            .add(Slider::new(&mut vol_pct, 0.0..=150.0).show_value(false))
                            .changed()
                        {
                            self.volume = vol_pct / 100.0;
                            self.engine.set_volume(self.volume);
                        }
                        ui.label(
                            RichText::new(format!("{vol_pct:.0}%"))
                                .size(11.5)
                                .color(theme::TEXT_PRIMARY),
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let next_speed = match (self.speed * 100.0).round() as i32 {
                                75 => 1.0,
                                100 => 1.25,
                                125 => 1.5,
                                _ => 0.75,
                            };
                            let spd_btn = Button::new(
                                RichText::new(format!("{:.2}x", self.speed))
                                    .size(11.5)
                                    .strong()
                                    .color(theme::ACCENT_BRIGHT),
                            )
                            .fill(theme::BG_ELEVATED)
                            .corner_radius(CornerRadius::same(10));
                            if ui.add(spd_btn).clicked() {
                                self.speed = next_speed;
                                self.engine.set_speed(self.speed);
                            }
                        });
                    });
                });
            });
    }
}

impl eframe::App for PicoPlayApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let (top_inset, bottom_inset) = self.safe_insets_pt(&ctx);
        let time_secs = self.started_at.elapsed().as_secs_f64();

        // Detect newly granted Android permission on resume.
        let perm_now = android::has_audio_permission();
        if perm_now && !self.has_permission {
            self.has_permission = true;
            self.start_scan();
        } else {
            self.has_permission = perm_now;
        }

        self.poll_scanner();

        let snap = self.engine.snapshot();

        // Take a lightweight snapshot of queue state for rendering this frame.
        let (tracks_snapshot, current_index, current_track, shuffle, repeat) =
            if let Ok(q) = self.engine.queue().lock() {
                (
                    q.tracks.clone(),
                    q.current_index,
                    q.current_track(),
                    q.shuffle,
                    q.repeat,
                )
            } else {
                (Vec::new(), None, None, false, RepeatMode::All)
            };

        if self.show_now_playing && current_track.is_some() {
            self.draw_now_playing_screen(
                ui,
                &snap,
                current_track.as_ref(),
                shuffle,
                repeat,
                top_inset,
                bottom_inset,
                time_secs,
            );
        } else {
            self.draw_top_bar(ui, top_inset, tracks_snapshot.len());
            self.draw_mini_player(ui, &snap, current_track.as_ref(), bottom_inset, time_secs);

            CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(theme::BG_OLED)
                        .inner_margin(Margin::symmetric(14, 8)),
                )
                .show(ui, |ui| {
                    if !self.has_permission {
                        self.draw_permission_banner(ui);
                    }

                    match self.active_tab {
                        ActiveTab::Songs => self.draw_songs_tab(
                            ui,
                            &snap,
                            current_index,
                            &tracks_snapshot,
                            time_secs,
                        ),
                        ActiveTab::Folders => self.draw_folders_tab(ui, &tracks_snapshot),
                        ActiveTab::Audio => {
                            self.draw_audio_tab(ui, &snap, tracks_snapshot.len())
                        }
                    }
                });
        }

        // Ultra-low-power reactive repaint scheduling:
        // - Scanning: 120ms
        // - Playing (Now Playing open): 60ms (~16 fps smooth visualizer & scrubber)
        // - Playing (Browse mode): 140ms (gentle equalizer + progress bar)
        // - Paused/Idle: 0 repaints (complete GPU/CPU sleep)
        if self.is_scanning {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if snap.is_playing {
            let ms = if self.show_now_playing { 60 } else { 140 };
            ctx.request_repaint_after(Duration::from_millis(ms));
        }
    }
}
