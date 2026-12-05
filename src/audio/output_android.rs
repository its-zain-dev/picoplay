use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use ndk::audio::{
    AudioCallbackResult, AudioContentType, AudioDirection, AudioFormat, AudioPerformanceMode,
    AudioSharingMode, AudioStream, AudioStreamBuilder, AudioUsage,
};

use super::SpscRingBuffer;

pub struct AndroidAudioOutput {
    stream: AudioStream,
    sample_rate: u32,
    requested_rate: u32,
    disconnected: Arc<AtomicBool>,
}

impl AndroidAudioOutput {
    pub fn open(
        desired_sample_rate: u32,
        ring: Arc<SpscRingBuffer>,
        is_playing: Arc<AtomicBool>,
        volume_bits: Arc<AtomicU32>,
        meter_bits: Arc<AtomicU32>,
    ) -> Result<Self, String> {
        let disconnected = Arc::new(AtomicBool::new(false));
        let disconnected_err = Arc::clone(&disconnected);
        let channels_atomic = Arc::new(AtomicUsize::new(2));
        let channels_cb = Arc::clone(&channels_atomic);

        let mut builder = AudioStreamBuilder::new()
            .map_err(|e| format!("AAudio builder failed: {e}"))?
            .direction(AudioDirection::Output)
            .sharing_mode(AudioSharingMode::Shared)
            .performance_mode(AudioPerformanceMode::PowerSaving)
            .usage(AudioUsage::Media)
            .content_type(AudioContentType::Music)
            .format(AudioFormat::PCM_Float)
            .channel_count(2);

        if (8_000..=192_000).contains(&desired_sample_rate) {
            builder = builder.sample_rate(desired_sample_rate as i32);
        }

        let stream = builder
            .data_callback(Box::new(move |_stream, audio_data, num_frames| {
                let frames = num_frames.max(0) as usize;
                let ch = channels_cb.load(Ordering::Relaxed).max(1);
                let out = unsafe {
                    std::slice::from_raw_parts_mut(audio_data.cast::<f32>(), frames * ch)
                };

                if !is_playing.load(Ordering::Acquire) {
                    out.fill(0.0);
                    meter_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                    return AudioCallbackResult::Continue;
                }

                let vol = f32::from_bits(volume_bits.load(Ordering::Relaxed)).clamp(0.0, 1.5);
                let mut sum_sq = 0.0f32;

                if ch == 2 {
                    let read_frames = ring.pop_stereo_slice(out, frames);
                    for sample in &mut out[..read_frames * 2] {
                        let v = (*sample * vol).clamp(-1.0, 1.0);
                        *sample = v;
                        sum_sq += v * v;
                    }
                    if read_frames < frames {
                        out[read_frames * 2..].fill(0.0);
                    }
                    if read_frames > 0 {
                        let rms = (sum_sq / (read_frames * 2) as f32).sqrt().min(1.0);
                        meter_bits.store(rms.to_bits(), Ordering::Relaxed);
                    } else {
                        meter_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                    }
                } else {
                    let mut tmp = [0.0f32; 2];
                    for f in 0..frames {
                        let got = ring.pop_stereo_slice(&mut tmp, 1);
                        let s = if got == 1 {
                            ((tmp[0] + tmp[1]) * 0.5 * vol).clamp(-1.0, 1.0)
                        } else {
                            0.0
                        };
                        sum_sq += s * s;
                        for c in 0..ch {
                            out[f * ch + c] = s;
                        }
                    }
                    if frames > 0 {
                        let rms = (sum_sq / frames as f32).sqrt().min(1.0);
                        meter_bits.store(rms.to_bits(), Ordering::Relaxed);
                    }
                }

                AudioCallbackResult::Continue
            }))
            .error_callback(Box::new(move |_stream, _err| {
                disconnected_err.store(true, Ordering::Release);
            }))
            .open_stream()
            .map_err(|e| format!("AAudio open_stream failed: {e}"))?;

        let actual_channels = stream.channel_count().max(1) as usize;
        channels_atomic.store(actual_channels, Ordering::Release);
        let sample_rate = stream.sample_rate().max(8_000) as u32;

        // Larger burst buffer for ultra-efficient power-saving background playback.
        let burst = stream.frames_per_burst().max(128);
        let _ = stream.set_buffer_size_in_frames(burst * 4);

        stream
            .request_start()
            .map_err(|e| format!("AAudio request_start failed: {e}"))?;

        Ok(Self {
            stream,
            sample_rate,
            requested_rate: desired_sample_rate,
            disconnected,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn requested_rate(&self) -> u32 {
        self.requested_rate
    }

    pub fn is_disconnected(&self) -> bool {
        self.disconnected.load(Ordering::Acquire)
    }

    pub fn set_active(&self, active: bool) {
        if active {
            let _ = self.stream.request_start();
        } else {
            let _ = self.stream.request_pause();
        }
    }
}

impl Drop for AndroidAudioOutput {
    fn drop(&mut self) {
        let _ = self.stream.request_stop();
    }
}
