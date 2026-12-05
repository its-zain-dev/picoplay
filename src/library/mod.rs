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
    pub bits_per_sample: u16,
    pub channels: u16,
    pub is_lossless: bool,
    pub file_size_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QualityTier {
    HiRes,
    Lossless,
    Standard,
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

    pub fn quality_tier(&self) -> QualityTier {
        if self.sample_rate > 48_000 || self.bits_per_sample > 16 {
            QualityTier::HiRes
        } else if self.is_lossless {
            QualityTier::Lossless
        } else {
            QualityTier::Standard
        }
    }

    pub fn quality_tag(&self) -> &'static str {
        match self.quality_tier() {
            QualityTier::HiRes => "HI-RES",
            QualityTier::Lossless => "LOSSLESS",
            QualityTier::Standard => "",
        }
    }

    pub fn spec_badge(&self) -> String {
        let mut parts = Vec::with_capacity(3);
        parts.push(self.format_label.clone());
        if self.bits_per_sample > 0 {
            parts.push(format!("{}-bit", self.bits_per_sample));
        }
        if self.sample_rate > 0 {
            let khz = self.sample_rate as f32 / 1000.0;
            if (khz - khz.round()).abs() < 0.05 {
                parts.push(format!("{khz:.0} kHz"));
            } else {
                parts.push(format!("{khz:.1} kHz"));
            }
        }
        parts.join(" • ")
    }

    pub fn initials(&self) -> String {
        let mut out = String::new();
        for ch in self.title.chars() {
            if ch.is_alphanumeric() {
                out.push(ch);
                if out.chars().count() >= 2 {
                    break;
                }
            }
        }
        if out.is_empty() {
            "PP".to_string()
        } else {
            out.to_uppercase()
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
}

/// Lightweight Xorshift64 PRNG so we need zero external `rand` crate.
pub struct FastRng {
    state: u64,
}

impl FastRng {
    pub fn from_seed(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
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

/// Shared playback queue owned behind an Arc<Mutex<...>> so background playback,
/// Android notification controls, and the UI always stay perfectly in sync.
pub struct PlaybackQueue {
    pub tracks: Vec<TrackInfo>,
    pub current_index: Option<usize>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    rng: FastRng,
}

impl PlaybackQueue {
    pub fn new(seed: u64) -> Self {
        Self {
            tracks: Vec::new(),
            current_index: None,
            shuffle: false,
            repeat: RepeatMode::All,
            rng: FastRng::from_seed(seed),
        }
    }

    pub fn current_track(&self) -> Option<TrackInfo> {
        self.current_index.and_then(|i| self.tracks.get(i)).cloned()
    }

    pub fn set_current(&mut self, index: usize) -> Option<TrackInfo> {
        if index < self.tracks.len() {
            self.current_index = Some(index);
            self.tracks.get(index).cloned()
        } else {
            None
        }
    }

    pub fn advance_next(&mut self, user_initiated: bool) -> Option<TrackInfo> {
        let effective_repeat = if user_initiated && self.repeat == RepeatMode::One {
            RepeatMode::All
        } else {
            self.repeat
        };
        let next = pick_next_index(
            self.tracks.len(),
            self.current_index,
            effective_repeat,
            self.shuffle,
            &mut self.rng,
        )?;
        self.current_index = Some(next);
        self.tracks.get(next).cloned()
    }

    pub fn advance_prev(&mut self) -> Option<TrackInfo> {
        let prev = pick_prev_index(self.tracks.len(), self.current_index, self.repeat)?;
        self.current_index = Some(prev);
        self.tracks.get(prev).cloned()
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

/// Strictly audio-only extensions — video containers like `.mp4`, `.mkv`, `.webm`, `.3gp`
/// are explicitly excluded so only music/audio tracks appear in the player.
pub fn is_supported_audio_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3"
            | "flac"
            | "alac"
            | "wav"
            | "aiff"
            | "aif"
            | "ogg"
            | "oga"
            | "opus"
            | "m4a"
            | "aac"
    )
}

pub fn is_lossless_extension(ext_upper: &str) -> bool {
    matches!(ext_upper, "FLAC" | "ALAC" | "WAV" | "AIFF" | "AIF")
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
    fn test_audio_only_extension_filter() {
        assert!(is_supported_audio_extension(Path::new("song.mp3")));
        assert!(is_supported_audio_extension(Path::new("hires.flac")));
        assert!(is_supported_audio_extension(Path::new("studio.wav")));
        assert!(is_supported_audio_extension(Path::new("apple.m4a")));
        assert!(is_supported_audio_extension(Path::new("voice.opus")));
        assert!(is_supported_audio_extension(Path::new("master.aiff")));
        // Video containers must be rejected
        assert!(!is_supported_audio_extension(Path::new("video.mp4")));
        assert!(!is_supported_audio_extension(Path::new("clip.mkv")));
        assert!(!is_supported_audio_extension(Path::new("movie.webm")));
        assert!(!is_supported_audio_extension(Path::new("camera.3gp")));
    }

    #[test]
    fn test_format_duration() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(65.9), "1:05");
        assert_eq!(format_duration(3661.0), "1:01:01");
    }

    #[test]
    fn test_pick_next_and_prev() {
        let mut rng = FastRng::from_seed(42);
        assert_eq!(
            pick_next_index(3, Some(0), RepeatMode::Off, false, &mut rng),
            Some(1)
        );
        assert_eq!(
            pick_next_index(3, Some(2), RepeatMode::Off, false, &mut rng),
            None
        );
        assert_eq!(
            pick_next_index(3, Some(2), RepeatMode::All, false, &mut rng),
            Some(0)
        );
        assert_eq!(
            pick_next_index(3, Some(1), RepeatMode::One, false, &mut rng),
            Some(1)
        );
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
