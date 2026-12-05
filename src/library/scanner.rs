use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use symphonia::core::codecs::audio::well_known::{CODEC_ID_ALAC, CODEC_ID_FLAC};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTag};

use super::{TrackInfo, is_lossless_extension, is_supported_audio_extension};

pub enum ScanEvent {
    Batch(Vec<TrackInfo>),
    Finished(usize),
}

pub fn default_scan_roots(extra_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for p in extra_roots {
        roots.push(p.clone());
    }

    #[cfg(target_os = "android")]
    {
        if let Some(ext) = crate::android::external_storage_dir() {
            for sub in [
                "Music",
                "Download",
                "Downloads",
                "Audio",
                "Podcasts",
                "Recordings",
            ] {
                roots.push(ext.join(sub));
            }
            roots.push(ext);
        } else {
            for candidate in [
                "/storage/emulated/0/Music",
                "/storage/emulated/0/Download",
                "/storage/emulated/0/Downloads",
                "/storage/emulated/0/Audio",
                "/storage/emulated/0/Podcasts",
                "/storage/emulated/0",
            ] {
                roots.push(PathBuf::from(candidate));
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let h = PathBuf::from(home);
            roots.push(h.join("Music"));
            roots.push(h.join("Downloads"));
        }
    }

    roots
}

pub fn scan_directories_async(roots: Vec<PathBuf>, tx: Sender<ScanEvent>) {
    std::thread::Builder::new()
        .name("picoplay-scanner".to_string())
        .spawn(move || {
            let mut seen_dirs = HashSet::new();
            let mut seen_files = HashSet::new();
            let mut batch = Vec::with_capacity(24);
            let mut total = 0usize;

            for root in roots {
                if !root.exists() {
                    continue;
                }
                walk_dir(
                    &root,
                    0,
                    &mut seen_dirs,
                    &mut seen_files,
                    &mut batch,
                    &mut total,
                    &tx,
                );
            }

            if !batch.is_empty() {
                let _ = tx.send(ScanEvent::Batch(batch));
            }
            let _ = tx.send(ScanEvent::Finished(total));
        })
        .ok();
}

fn walk_dir(
    dir: &Path,
    depth: usize,
    seen_dirs: &mut HashSet<PathBuf>,
    seen_files: &mut HashSet<PathBuf>,
    batch: &mut Vec<TrackInfo>,
    total: &mut usize,
    tx: &Sender<ScanEvent>,
) {
    if depth > 8 {
        return;
    }
    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !seen_dirs.insert(canon) {
        return;
    }

    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    let mut subdirs = Vec::new();
    let mut files = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if matches!(
                name_str.as_ref(),
                "Android"
                    | "DCIM"
                    | "Pictures"
                    | "Movies"
                    | "Alarms"
                    | "Notifications"
                    | "Ringtones"
                    | "cache"
            ) {
                continue;
            }
            subdirs.push(path);
        } else if is_supported_audio_extension(&path) {
            files.push(path);
        }
    }

    files.sort();
    subdirs.sort();

    for file_path in files {
        let canon_file = std::fs::canonicalize(&file_path).unwrap_or_else(|_| file_path.clone());
        if !seen_files.insert(canon_file) {
            continue;
        }
        if let Some(info) = probe_track_info(&file_path) {
            *total += 1;
            batch.push(info);
            if batch.len() >= 16 {
                let chunk = std::mem::replace(batch, Vec::with_capacity(24));
                if tx.send(ScanEvent::Batch(chunk)).is_err() {
                    return;
                }
            }
        }
    }

    for sub in subdirs {
        walk_dir(&sub, depth + 1, seen_dirs, seen_files, batch, total, tx);
    }
}

pub fn probe_track_info(path: &Path) -> Option<TrackInfo> {
    if !is_supported_audio_extension(path) {
        return None;
    }

    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Track")
        .to_string();

    let folder = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("Music")
        .to_string();

    let ext_label = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("AUDIO")
        .to_ascii_uppercase();

    let file_size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if file_size_bytes < 1024 {
        return None;
    }

    let mut track_info = TrackInfo {
        path: path.to_path_buf(),
        folder,
        title: fallback_title,
        artist: String::new(),
        album: String::new(),
        duration_secs: 0.0,
        is_lossless: is_lossless_extension(&ext_label),
        format_label: ext_label,
        sample_rate: 0,
        bits_per_sample: 0,
        channels: 2,
        file_size_bytes,
    };

    let Ok(file) = File::open(path) else {
        return None;
    };

    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let fmt_opts = FormatOptions::default().prebuild_seek_index(false);
    let meta_opts = MetadataOptions::default();

    let Ok(mut format) = symphonia::default::get_probe().probe(&hint, mss, fmt_opts, meta_opts)
    else {
        return Some(track_info);
    };

    // Strictly reject any file containing a video track (e.g. misnamed video container).
    if format
        .tracks()
        .iter()
        .any(|t| t.track_type() == Some(TrackType::Video))
    {
        return None;
    }

    let audio_track = format
        .tracks()
        .iter()
        .find(|t| t.track_type() == Some(TrackType::Audio))
        .or_else(|| format.tracks().first())?;

    if let Some(CodecParameters::Audio(audio_params)) = &audio_track.codec_params {
        if let Some(sr) = audio_params.sample_rate {
            track_info.sample_rate = sr;
        }
        if let Some(bps) = audio_params
            .bits_per_sample
            .or(audio_params.bits_per_coded_sample)
        {
            track_info.bits_per_sample = bps as u16;
        }
        if let Some(ch) = &audio_params.channels {
            track_info.channels = ch.count() as u16;
        }
        if audio_params.codec == CODEC_ID_FLAC {
            track_info.format_label = "FLAC".to_string();
            track_info.is_lossless = true;
        } else if audio_params.codec == CODEC_ID_ALAC {
            track_info.format_label = "ALAC".to_string();
            track_info.is_lossless = true;
        }

        if let (Some(tb), Some(frames)) = (audio_track.time_base, audio_track.num_frames) {
            if let Some(t) = tb.calc_duration(frames.into()) {
                track_info.duration_secs = t.as_secs_f64();
            }
        } else if let (Some(sr), Some(frames)) = (audio_params.sample_rate, audio_track.num_frames)
        {
            if sr > 0 {
                track_info.duration_secs = frames as f64 / sr as f64;
            }
        }
    }

    if let Some(rev) = format.metadata().skip_to_latest() {
        for tag in &rev.media.tags {
            match &tag.std {
                Some(StandardTag::TrackTitle(v)) if !v.trim().is_empty() => {
                    track_info.title = v.trim().to_string();
                }
                Some(StandardTag::Artist(v)) if !v.trim().is_empty() => {
                    track_info.artist = v.trim().to_string();
                }
                Some(StandardTag::AlbumArtist(v))
                    if track_info.artist.is_empty() && !v.trim().is_empty() =>
                {
                    track_info.artist = v.trim().to_string();
                }
                Some(StandardTag::Album(v)) if !v.trim().is_empty() => {
                    track_info.album = v.trim().to_string();
                }
                _ => {}
            }
        }
    }

    Some(track_info)
}
