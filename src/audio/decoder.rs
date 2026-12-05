use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

static CODEC_REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();

fn codec_registry() -> &'static CodecRegistry {
    CODEC_REGISTRY.get_or_init(|| {
        let mut reg = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut reg);
        reg.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
        reg
    })
}

pub enum DecodeOutcome {
    Frames,
    Eof,
    Error(String),
}

pub struct AudioDecoderSession {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    sample_rate: u32,
    bits_per_sample: u16,
    channels: usize,
    time_base: Option<TimeBase>,
    duration_secs: f64,
    position_secs: f64,
    scratch_f32: Vec<f32>,
}

impl AudioDecoderSession {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let fmt_opts = FormatOptions::default();
        let meta_opts = MetadataOptions::default();

        let format = symphonia::default::get_probe()
            .probe(&hint, mss, fmt_opts, meta_opts)
            .map_err(|e| format!("Unsupported or corrupt audio file: {e}"))?;

        let track = format
            .tracks()
            .iter()
            .find(|t| t.track_type() == Some(TrackType::Audio))
            .or_else(|| format.tracks().first())
            .ok_or_else(|| "No audio track found".to_string())?;

        let track_id = track.id;
        let time_base = track.time_base;

        let audio_params = match &track.codec_params {
            Some(CodecParameters::Audio(p)) => p,
            _ => return Err("Track does not contain audio codec parameters".to_string()),
        };

        let sample_rate = audio_params.sample_rate.unwrap_or(44_100);
        let bits_per_sample = audio_params
            .bits_per_sample
            .or(audio_params.bits_per_coded_sample)
            .unwrap_or(16) as u16;
        let channels = audio_params
            .channels
            .as_ref()
            .map(|c| c.count())
            .unwrap_or(2)
            .max(1);

        let duration_secs = if let (Some(tb), Some(frames)) = (track.time_base, track.num_frames) {
            tb.calc_duration(frames.into())
                .map(|t| t.as_secs_f64())
                .unwrap_or(0.0)
        } else if let Some(frames) = track.num_frames {
            if sample_rate > 0 {
                frames as f64 / sample_rate as f64
            } else {
                0.0
            }
        } else {
            0.0
        };

        let decoder_opts = AudioDecoderOptions::default().gapless(true);
        let decoder = codec_registry()
            .make_audio_decoder(audio_params, &decoder_opts)
            .map_err(|e| format!("Failed to create audio decoder: {e}"))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            sample_rate,
            bits_per_sample,
            channels,
            time_base,
            duration_secs,
            position_secs: 0.0,
            scratch_f32: Vec::with_capacity(8192),
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn bits_per_sample(&self) -> u16 {
        self.bits_per_sample
    }

    pub fn duration_secs(&self) -> f64 {
        self.duration_secs
    }

    pub fn position_secs(&self) -> f64 {
        self.position_secs
    }

    pub fn seek(&mut self, target_secs: f64) -> Result<f64, String> {
        let clamped = target_secs.max(0.0);
        let time = Time::try_from_secs_f64(clamped)
            .ok_or_else(|| "Invalid seek timestamp".to_string())?;

        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|e| format!("Seek failed: {e}"))?;

        self.decoder.reset();

        if let Some(tb) = self.time_base {
            if let Some(t) = tb.calc_time(seeked.actual_ts) {
                self.position_secs = t.as_secs_f64();
                return Ok(self.position_secs);
            }
        }
        self.position_secs = clamped;
        Ok(self.position_secs)
    }

    pub fn decode_next_stereo(&mut self, out_stereo: &mut Vec<[f32; 2]>) -> DecodeOutcome {
        out_stereo.clear();

        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(pkt)) => pkt,
                Ok(None) => return DecodeOutcome::Eof,
                Err(Error::ResetRequired) => return DecodeOutcome::Eof,
                Err(e) => return DecodeOutcome::Error(format!("Demux error: {e}")),
            };

            if packet.track_id != self.track_id {
                continue;
            }

            if let Some(tb) = self.time_base {
                if let Some(t) = tb.calc_time(packet.pts) {
                    self.position_secs = t.as_secs_f64();
                }
            }

            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    if decoded.is_empty() {
                        continue;
                    }
                    let spec = decoded.spec().clone();
                    if spec.rate() > 0 {
                        self.sample_rate = spec.rate();
                    }
                    let ch = spec.channels().count().max(1);
                    self.channels = ch;

                    decoded.copy_to_vec_interleaved::<f32>(&mut self.scratch_f32);
                    let frames = self.scratch_f32.len() / ch;
                    out_stereo.reserve(frames);

                    if ch == 1 {
                        for &s in &self.scratch_f32[..frames] {
                            out_stereo.push([s, s]);
                        }
                    } else {
                        for chunk in self.scratch_f32[..frames * ch].chunks_exact(ch) {
                            out_stereo.push([chunk[0], chunk[1]]);
                        }
                    }

                    if self.time_base.is_none() && self.sample_rate > 0 {
                        self.position_secs += frames as f64 / self.sample_rate as f64;
                    }

                    return DecodeOutcome::Frames;
                }
                Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => {
                    continue;
                }
                Err(Error::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return DecodeOutcome::Error(format!("Decode error: {e}")),
            }
        }
    }
}

/// Pure-Rust streaming stereo resampler using cubic Hermite interpolation.
/// Zero-copy 1:1 bypass when source rate matches device rate at 1.0x speed.
pub struct StreamingResampler {
    history: [[f32; 2]; 4],
    primed: usize,
    phase: f64,
}

impl StreamingResampler {
    pub fn new() -> Self {
        Self {
            history: [[0.0, 0.0]; 4],
            primed: 0,
            phase: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.history = [[0.0, 0.0]; 4];
        self.primed = 0;
        self.phase = 0.0;
    }

    pub fn process(
        &mut self,
        input: &[[f32; 2]],
        src_rate: u32,
        dst_rate: u32,
        speed: f32,
        output: &mut Vec<[f32; 2]>,
    ) {
        output.clear();
        if input.is_empty() || src_rate == 0 || dst_rate == 0 {
            return;
        }

        let step = (src_rate as f64 / dst_rate as f64) * (speed.clamp(0.25, 3.0) as f64);

        // Bit-transparent fast path: exact 1:1 native sample rate & 1.0x speed
        if (step - 1.0).abs() < 1e-6 && self.phase == 0.0 {
            output.extend_from_slice(input);
            if input.len() >= 4 {
                self.history.copy_from_slice(&input[input.len() - 4..]);
                self.primed = 4;
            }
            return;
        }

        let total_avail = self.primed + input.len();
        if total_avail < 4 {
            for &s in input {
                self.push_history(s);
            }
            return;
        }

        while self.phase < (input.len() as f64) {
            let i = self.phase.floor() as isize;
            let t = (self.phase - i as f64) as f32;

            let s0 = self.sample_at(input, i - 1);
            let s1 = self.sample_at(input, i);
            let s2 = self.sample_at(input, i + 1);
            let s3 = self.sample_at(input, i + 2);

            output.push([
                hermite(s0[0], s1[0], s2[0], s3[0], t),
                hermite(s0[1], s1[1], s2[1], s3[1], t),
            ]);

            self.phase += step;
        }

        self.phase -= input.len() as f64;
        for &s in input {
            self.push_history(s);
        }
    }

    fn push_history(&mut self, frame: [f32; 2]) {
        self.history[0] = self.history[1];
        self.history[1] = self.history[2];
        self.history[2] = self.history[3];
        self.history[3] = frame;
        if self.primed < 4 {
            self.primed += 1;
        }
    }

    #[inline]
    fn sample_at(&self, input: &[[f32; 2]], idx: isize) -> [f32; 2] {
        if idx >= 0 {
            let u = idx as usize;
            if u < input.len() {
                return input[u];
            }
            return *input.last().unwrap_or(&[0.0, 0.0]);
        }
        let hist_idx = 4isize + idx;
        if hist_idx >= 0 && (hist_idx as usize) < 4 {
            self.history[hist_idx as usize]
        } else {
            self.history[0]
        }
    }
}

#[inline]
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resampler_1_to_1_and_upsample() {
        let mut resampler = StreamingResampler::new();
        let input: Vec<[f32; 2]> = (0..441)
            .map(|i| [i as f32 / 441.0, -(i as f32 / 441.0)])
            .collect();
        let mut out = Vec::new();

        resampler.process(&input, 44100, 44100, 1.0, &mut out);
        assert_eq!(out.len(), 441);

        resampler.reset();
        resampler.process(&input, 44100, 48000, 1.0, &mut out);
        assert!((out.len() as isize - 480).abs() <= 2);
    }
}
