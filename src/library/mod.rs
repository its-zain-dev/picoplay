pub mod scanner;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub path: PathBuf,
    pub folder: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_secs: f64,
    pub format_label: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub file_size_bytes: u64,
}

impl TrackInfo {
    pub fn display_subtitle(&self) -> String {
        match (self.artist.is_empty(), self.album.is_empty()) {
            (false, false) => format!("{} • {}", self.artist, self.album),
            (false, true) => self.artist.clone(),
            (true, false) => self.album.clone(),
            (true, true) => self.folder.clone(),
        }
    }

    pub fn spec_badge(&self) -> String {
        if self.sample_rate > 0 {
            let khz = self.sample_rate as f32 / 1000.0;
            if (khz - khz.round()).abs() < 0.05 {
                format!("{} • {:.0} kHz • {}ch", self.format_label, khz, self.channels)
            } else {
                format!("{} • {:.1} kHz • {}ch", self.format_label, khz, self.channels)
            }
        } else {
            self.format_label.clone()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Repeat: Off",
            Self::All => "Repeat: All",
            Self::One => "Repeat: 1",
        }
    }
}

/// Lightweight Xorshift64 PRNG so we need zero external `rand` crate.
pub struct FastRng {
    state: u64,
}

impl FastRng {
    pub fn from_seed(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    pub fn next_usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        (self.next_u64() % bound as u64) as usize
    }
}

pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let rem = total % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{rem:02}")
    } else {
        format!("{mins}:{rem:02}")
    }
}

pub fn is_supported_audio_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "aac" | "mp4" | "alac"
    )
}

pub fn group_by_folder(tracks: &[TrackInfo]) -> BTreeMap<String, Vec<usize>> {
    let mut map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, t) in tracks.iter().enumerate() {
        map.entry(t.folder.clone()).or_default().push(idx);
    }
    map
}

pub fn pick_next_index(
    total: usize,
    current: Option<usize>,
    repeat: RepeatMode,
    shuffle: bool,
    rng: &mut FastRng,
) -> Option<usize> {
    if total == 0 {
        return None;
    }
    if repeat == RepeatMode::One {
        return current.or(Some(0));
    }
    if shuffle && total > 1 {
        let cur = current.unwrap_or(0);
        let mut candidate = rng.next_usize(total);
        if candidate == cur {
            candidate = (candidate + 1) % total;
        }
        return Some(candidate);
    }
    match current {
        None => Some(0),
        Some(i) if i + 1 < total => Some(i + 1),
        Some(_) if repeat == RepeatMode::All => Some(0),
        Some(_) => None,
    }
}

pub fn pick_prev_index(
    total: usize,
    current: Option<usize>,
    repeat: RepeatMode,
) -> Option<usize> {
    if total == 0 {
        return None;
    }
    match current {
        None => Some(0),
        Some(0) => {
            if repeat == RepeatMode::All {
                Some(total - 1)
            } else {
                Some(0)
            }
        }
        Some(i) => Some(i - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_duration() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(65.9), "1:05");
        assert_eq!(format_duration(3661.0), "1:01:01");
    }

    #[test]
    fn test_pick_next_and_prev() {
        let mut rng = FastRng::from_seed(42);
        assert_eq!(pick_next_index(3, Some(0), RepeatMode::Off, false, &mut rng), Some(1));
        assert_eq!(pick_next_index(3, Some(2), RepeatMode::Off, false, &mut rng), None);
        assert_eq!(pick_next_index(3, Some(2), RepeatMode::All, false, &mut rng), Some(0));
        assert_eq!(pick_next_index(3, Some(1), RepeatMode::One, false, &mut rng), Some(1));
        assert_eq!(pick_prev_index(3, Some(0), RepeatMode::Off), Some(0));
        assert_eq!(pick_prev_index(3, Some(0), RepeatMode::All), Some(2));
        assert_eq!(pick_prev_index(3, Some(2), RepeatMode::Off), Some(1));
    }

    #[test]
    fn test_shuffle_avoids_repeat_when_multiple() {
        let mut rng = FastRng::from_seed(12345);
        for cur in 0..5 {
            let next = pick_next_index(5, Some(cur), RepeatMode::Off, true, &mut rng).unwrap();
            assert_ne!(next, cur);
        }
    }
}
