pub mod theme;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{
    Align, Button, CentralPanel, CornerRadius, Frame, Layout, Margin, Panel, RichText,
    ScrollArea, Sense, Slider, Stroke, TextEdit, Vec2,
};

use crate::android;
use crate::audio::{AudioEngine, AudioSnapshot};
use crate::library::scanner::{ScanEvent, default_scan_roots, scan_directories_async};
use crate::library::{
    FastRng, RepeatMode, TrackInfo, format_duration, group_by_folder, pick_next_index,
    pick_prev_index,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Songs,
    Folders,
    Engine,
}

pub struct PicoPlayApp {
    engine: AudioEngine,
    tracks: Vec<TrackInfo>,
    filtered_indices: Vec<usize>,
    current_index: Option<usize>,
    selected_folder: Option<String>,
    search_query: String,
    active_tab: ActiveTab,

    shuffle: bool,
    repeat: RepeatMode,
    rng: FastRng,

    scan_rx: Option<Receiver<ScanEvent>>,
    is_scanning: bool,
    has_permission: bool,
    permission_requested_once: bool,
    custom_path_input: String,
    extra_roots: Vec<PathBuf>,

    last_finished_seq: u64,
    seeking_secs: Option<f64>,
    volume: f32,
    speed: f32,
    status_note: Option<String>,
}

impl PicoPlayApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);

        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x517c_c1b7_2722_0a95);

        let has_permission = android::has_audio_permission();
        let mut app = Self {
            engine: AudioEngine::new(),
            tracks: Vec::new(),
            filtered_indices: Vec::new(),
            current_index: None,
            selected_folder: None,
            search_query: String::new(),
            active_tab: ActiveTab::Songs,
            shuffle: false,
            repeat: RepeatMode::All,
            rng: FastRng::from_seed(seed),
            scan_rx: None,
            is_scanning: false,
            has_permission,
            permission_requested_once: false,
            custom_path_input: String::new(),
            extra_roots: Vec::new(),
            last_finished_seq: 0,
            seeking_secs: None,
            volume: 1.0,
            speed: 1.0,
            status_note: None,
        };

        if app.has_permission {
            app.start_scan();
        } else {
            android::request_audio_permission();
            app.permission_requested_once = true;
        }

        app
    }

    fn start_scan(&mut self) {
        self.tracks.clear();
        self.filtered_indices.clear();
        self.current_index = None;
        self.status_note = None;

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
                        self.tracks.extend(batch);
                        added = true;
                    }
                    ScanEvent::Finished(_count) => {
                        finished = true;
                    }
                }
            }
        }

        if added {
            self.rebuild_filter();
        }
        if finished {
            self.is_scanning = false;
            self.scan_rx = None;
            self.tracks.sort_by(|a, b| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            });
            self.rebuild_filter();
        }
    }

    fn rebuild_filter(&mut self) {
        let q = self.search_query.trim().to_ascii_lowercase();
        self.filtered_indices.clear();
        for (idx, t) in self.tracks.iter().enumerate() {
            if let Some(ref folder) = self.selected_folder {
                if &t.folder != folder {
                    continue;
                }
            }
            if q.is_empty()
                || t.title.to_ascii_lowercase().contains(&q)
                || t.artist.to_ascii_lowercase().contains(&q)
                || t.album.to_ascii_lowercase().contains(&q)
                || t.folder.to_ascii_lowercase().contains(&q)
            {
                self.filtered_indices.push(idx);
            }
        }
    }

    fn play_index(&mut self, index: usize) {
        if let Some(track) = self.tracks.get(index) {
            self.current_index = Some(index);
            self.seeking_secs = None;
            self.engine.play_track(track.path.clone());
        }
    }

    fn play_next(&mut self) {
        if let Some(next) = pick_next_index(
            self.tracks.len(),
            self.current_index,
            self.repeat,
            self.shuffle,
            &mut self.rng,
        ) {
            self.play_index(next);
        } else {
            self.engine.stop();
        }
    }

    fn play_prev(&mut self, snap: &AudioSnapshot) {
        if snap.position_secs > 3.0 {
            self.engine.seek_to(0.0);
            return;
        }
        if let Some(prev) = pick_prev_index(self.tracks.len(), self.current_index, self.repeat) {
            self.play_index(prev);
        }
    }

    fn draw_top_bar(&mut self, ui: &mut egui::Ui) {
        Panel::top("picoplay_top_bar")
            .frame(
                Frame::new()
                    .fill(theme::BG_OLED)
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("PicoPlay")
                            .size(22.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("RUST")
                            .size(10.0)
                            .strong()
                            .color(theme::ACCENT_BRIGHT),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let scan_label = if self.is_scanning { "Scanning..." } else { "Scan" };
                        if ui
                            .add_enabled(!self.is_scanning, Button::new(scan_label))
                            .clicked()
                        {
                            if android::has_audio_permission() {
                                self.has_permission = true;
                                self.start_scan();
                            } else {
                                android::request_audio_permission();
                            }
                        }
                    });
                });

                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    self.tab_pill(ui, ActiveTab::Songs, &format!("Songs ({})", self.tracks.len()));
                    self.tab_pill(ui, ActiveTab::Folders, "Folders");
                    self.tab_pill(ui, ActiveTab::Engine, "Engine");
                });
            });
    }

    fn tab_pill(&mut self, ui: &mut egui::Ui, tab: ActiveTab, label: &str) {
        let active = self.active_tab == tab;
        let fill = if active {
            theme::ACCENT
        } else {
            theme::BG_ELEVATED
        };
        let text_col = if active {
            theme::BG_OLED
        } else {
            theme::TEXT_PRIMARY
        };
        let btn = Button::new(RichText::new(label).size(13.5).strong().color(text_col))
            .fill(fill)
            .corner_radius(CornerRadius::same(18))
            .min_size(Vec2::new(72.0, 34.0));
        if ui.add(btn).clicked() {
            self.active_tab = tab;
        }
    }

    fn draw_permission_banner(&mut self, ui: &mut egui::Ui) {
        theme::card_frame().show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Audio Storage Permission Needed")
                        .size(15.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(
                        "Grant read access to audio files so PicoPlay can scan your Music and Downloads folders.",
                    )
                    .size(12.5)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(6.0);
                let btn = Button::new(
                    RichText::new("Grant Permission")
                        .strong()
                        .color(theme::BG_OLED),
                )
                .fill(theme::ACCENT)
                .min_size(Vec2::new(160.0, 40.0));
                if ui.add(btn).clicked() {
                    android::request_audio_permission();
                }
            });
        });
        ui.add_space(8.0);
    }

    fn draw_songs_tab(&mut self, ui: &mut egui::Ui, snap: &AudioSnapshot) {
        ui.horizontal(|ui| {
            let search = TextEdit::singleline(&mut self.search_query)
                .hint_text("Search title, artist, album...")
                .desired_width(f32::INFINITY);
            if ui.add(search).changed() {
                self.rebuild_filter();
            }
        });

        if let Some(folder) = self.selected_folder.clone() {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Folder: {folder}"))
                        .size(12.5)
                        .color(theme::ACCENT_BRIGHT),
                );
                if ui.small_button("Show All").clicked() {
                    self.selected_folder = None;
                    self.rebuild_filter();
                }
            });
        }

        ui.add_space(6.0);

        if self.filtered_indices.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                let msg = if self.is_scanning {
                    "Scanning device audio files..."
                } else if !self.has_permission {
                    "Waiting for audio storage permission."
                } else {
                    "No audio files found. Place MP3/FLAC/OGG/M4A/WAV files in Music or Downloads, or add a folder in Engine."
                };
                ui.label(RichText::new(msg).size(14.0).color(theme::TEXT_MUTED));
            });
            return;
        }

        let row_height = 64.0;
        let total_rows = self.filtered_indices.len();
        let mut clicked_index: Option<usize> = None;

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_height, total_rows, |ui, row_range| {
                for row in row_range {
                    let track_idx = self.filtered_indices[row];
                    let track = &self.tracks[track_idx];
                    let is_current = self.current_index == Some(track_idx);

                    let bg = if is_current {
                        theme::BG_ACTIVE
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
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_min_height(44.0);
                            ui.horizontal(|ui| {
                                let icon = if is_current && snap.is_playing {
                                    "▶"
                                } else if is_current {
                                    "⏸"
                                } else {
                                    "♪"
                                };
                                ui.label(
                                    RichText::new(icon).size(18.0).color(if is_current {
                                        theme::ACCENT_BRIGHT
                                    } else {
                                        theme::TEXT_FAINT
                                    }),
                                );
                                ui.add_space(4.0);

                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 68.0).max(80.0));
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
                                        ui.label(
                                            RichText::new(format_duration(track.duration_secs))
                                                .size(12.5)
                                                .color(theme::TEXT_MUTED),
                                        );
                                        ui.label(
                                            RichText::new(&track.format_label)
                                                .size(10.0)
                                                .color(theme::TEXT_FAINT),
                                        );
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
            self.play_index(idx);
        }
    }

    fn draw_folders_tab(&mut self, ui: &mut egui::Ui) {
        let grouped = group_by_folder(&self.tracks);
        if grouped.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("No folders indexed yet.")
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
                    let resp = theme::card_frame()
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("📁  {folder}"))
                                        .size(15.0)
                                        .strong()
                                        .color(theme::TEXT_PRIMARY),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{} tracks", indices.len()))
                                            .size(12.5)
                                            .color(theme::ACCENT_BRIGHT),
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

    fn draw_engine_tab(&mut self, ui: &mut egui::Ui, snap: &AudioSnapshot) {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                theme::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Playback Controls")
                            .size(15.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Volume").color(theme::TEXT_MUTED));
                        let mut vol_pct = (self.volume * 100.0).round();
                        if ui
                            .add(Slider::new(&mut vol_pct, 0.0..=150.0).suffix("%"))
                            .changed()
                        {
                            self.volume = vol_pct / 100.0;
                            self.engine.set_volume(self.volume);
                        }
                    });

                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Speed").color(theme::TEXT_MUTED));
                        for s in [0.75f32, 1.0, 1.25, 1.5] {
                            let active = (self.speed - s).abs() < 0.01;
                            let btn = Button::new(RichText::new(format!("{s}x")).color(if active {
                                theme::BG_OLED
                            } else {
                                theme::TEXT_PRIMARY
                            }))
                            .fill(if active {
                                theme::ACCENT
                            } else {
                                theme::BG_ELEVATED
                            });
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
                        RichText::new("Add Custom Folder")
                            .size(15.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.custom_path_input)
                                .hint_text("/storage/emulated/0/MyMusic")
                                .desired_width(ui.available_width() - 80.0),
                        );
                        if ui.button("Add").clicked() {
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
                        RichText::new("Lightweight Rust Engine Telemetry")
                            .size(15.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "• 100% Pure Rust (NativeActivity + Symphonia + AAudio + egui/glow)",
                        )
                        .size(12.5)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new(format!(
                            "• Sample Rate: {} Hz -> {} Hz device",
                            snap.src_sample_rate, snap.device_sample_rate
                        ))
                        .size(12.5)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new(format!(
                            "• Lock-Free Ring Buffer: {:.0}% full",
                            snap.buffer_fill_ratio * 100.0
                        ))
                        .size(12.5)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new(format!("• Indexed Tracks: {}", self.tracks.len()))
                            .size(12.5)
                            .color(theme::TEXT_MUTED),
                    );
                    if let Some(ref err) = snap.last_error {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Last Audio Notice: {err}"))
                                .size(12.0)
                                .color(theme::DANGER),
                        );
                    }
                });
            });
    }

    fn draw_player_dock(&mut self, ui: &mut egui::Ui, snap: &AudioSnapshot) {
        let current_track = self.current_index.and_then(|i| self.tracks.get(i)).cloned();

        Panel::bottom("picoplay_player_dock")
            .frame(
                Frame::new()
                    .fill(theme::BG_SURFACE)
                    .stroke(Stroke::new(1.0, theme::BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(14, 12)),
            )
            .show(ui, |ui| {
                // Minimal live RMS meter bar (zero allocation)
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 3.0),
                    Sense::hover(),
                );
                let painter = ui.painter();
                painter.rect_filled(rect, CornerRadius::same(2), theme::BG_ELEVATED);
                let level = (snap.meter_rms * 2.2).clamp(0.0, 1.0);
                if level > 0.01 {
                    let mut fill_rect = rect;
                    fill_rect.set_width(rect.width() * level);
                    painter.rect_filled(fill_rect, CornerRadius::same(2), theme::ACCENT_BRIGHT);
                }

                ui.add_space(6.0);

                // Track info header
                if let Some(ref track) = current_track {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((ui.available_width() - 96.0).max(100.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&track.title)
                                        .size(15.5)
                                        .strong()
                                        .color(theme::TEXT_PRIMARY),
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
                            ui.label(
                                RichText::new(track.spec_badge())
                                    .size(10.5)
                                    .color(theme::ACCENT_BRIGHT),
                            );
                        });
                    });
                } else {
                    ui.label(
                        RichText::new("Tap any song to play")
                            .size(14.0)
                            .color(theme::TEXT_MUTED),
                    );
                }

                ui.add_space(4.0);

                // Seek slider
                let total_dur = if snap.duration_secs > 0.0 {
                    snap.duration_secs
                } else {
                    current_track
                        .as_ref()
                        .map(|t| t.duration_secs)
                        .unwrap_or(0.0)
                };
                let max_seek = total_dur.max(1.0);
                let mut slider_val = self.seeking_secs.unwrap_or(snap.position_secs).min(max_seek);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_duration(slider_val))
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                    );
                    let slider_w = (ui.available_width() - 48.0).max(80.0);
                    ui.spacing_mut().slider_width = slider_w;
                    let resp = ui.add_enabled(
                        current_track.is_some() && total_dur > 0.0,
                        Slider::new(&mut slider_val, 0.0..=max_seek).show_value(false),
                    );
                    if resp.dragged() {
                        self.seeking_secs = Some(slider_val);
                    }
                    if resp.drag_stopped() {
                        self.engine.seek_to(slider_val);
                        self.seeking_secs = None;
                    } else if resp.clicked() {
                        self.engine.seek_to(slider_val);
                    }
                    ui.label(
                        RichText::new(format_duration(total_dur))
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                    );
                });

                ui.add_space(6.0);

                // Transport buttons centered
                ui.horizontal(|ui| {
                    let avail = ui.available_width();
                    let pad = ((avail - 280.0) * 0.5).max(0.0);
                    if pad > 0.0 {
                        ui.add_space(pad);
                    }

                    // Shuffle
                    let shuf_col = if self.shuffle {
                        theme::ACCENT_BRIGHT
                    } else {
                        theme::TEXT_MUTED
                    };
                    if ui
                        .add(
                            Button::new(RichText::new("SHF").size(12.0).strong().color(shuf_col))
                                .min_size(Vec2::new(46.0, 42.0)),
                        )
                        .clicked()
                    {
                        self.shuffle = !self.shuffle;
                    }

                    // Previous
                    if ui
                        .add(
                            Button::new(RichText::new("⏮").size(18.0))
                                .min_size(Vec2::new(48.0, 44.0)),
                        )
                        .clicked()
                    {
                        self.play_prev(snap);
                    }

                    // Play / Pause
                    let play_icon = if snap.is_playing { "⏸" } else { "▶" };
                    let play_btn = Button::new(
                        RichText::new(play_icon)
                            .size(22.0)
                            .strong()
                            .color(theme::BG_OLED),
                    )
                    .fill(theme::ACCENT)
                    .corner_radius(CornerRadius::same(24))
                    .min_size(Vec2::new(56.0, 48.0));
                    if ui.add(play_btn).clicked() {
                        if current_track.is_some() {
                            self.engine.set_playing(!snap.is_playing);
                        } else if let Some(&first_idx) = self.filtered_indices.first() {
                            self.play_index(first_idx);
                        }
                    }

                    // Next
                    if ui
                        .add(
                            Button::new(RichText::new("⏭").size(18.0))
                                .min_size(Vec2::new(48.0, 44.0)),
                        )
                        .clicked()
                    {
                        self.play_next();
                    }

                    // Repeat
                    let rep_label = match self.repeat {
                        RepeatMode::Off => "OFF",
                        RepeatMode::All => "ALL",
                        RepeatMode::One => "1x",
                    };
                    let rep_col = if self.repeat == RepeatMode::Off {
                        theme::TEXT_MUTED
                    } else {
                        theme::ACCENT_BRIGHT
                    };
                    if ui
                        .add(
                            Button::new(RichText::new(rep_label).size(12.0).strong().color(rep_col))
                                .min_size(Vec2::new(46.0, 42.0)),
                        )
                        .clicked()
                    {
                        self.repeat = self.repeat.cycle();
                    }
                });
            });
    }
}

impl eframe::App for PicoPlayApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Detect newly-granted Android runtime permission on resume.
        let perm_now = android::has_audio_permission();
        if perm_now && !self.has_permission {
            self.has_permission = true;
            self.start_scan();
        } else {
            self.has_permission = perm_now;
        }

        self.poll_scanner();

        let snap = self.engine.snapshot();
        if snap.track_finished_seq != self.last_finished_seq {
            self.last_finished_seq = snap.track_finished_seq;
            self.play_next();
        }

        self.draw_top_bar(ui);
        self.draw_player_dock(ui, &snap);

        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_OLED)
                    .inner_margin(Margin::symmetric(12, 8)),
            )
            .show(ui, |ui| {
                if !self.has_permission {
                    self.draw_permission_banner(ui);
                }

                match self.active_tab {
                    ActiveTab::Songs => self.draw_songs_tab(ui, &snap),
                    ActiveTab::Folders => self.draw_folders_tab(ui),
                    ActiveTab::Engine => self.draw_engine_tab(ui, &snap),
                }
            });

        // Ultra-low-power reactive repaint scheduling:
        // - While scanning: 120ms
        // - While playing: 150ms (smooth progress & meter without burning GPU/battery)
        // - When paused/idle: 0 repaints (complete CPU/GPU sleep)
        if self.is_scanning {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if snap.is_playing {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }
}
