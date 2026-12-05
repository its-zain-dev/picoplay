pub mod decoder;
#[cfg(target_os = "android")]
pub mod output_android;

use std::cell::UnsafeCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use decoder::{AudioDecoderSession, DecodeOutcome, StreamingResampler};

const RING_CAPACITY_FRAMES: usize = 65_536; // ~1.36s @ 48kHz stereo (~512 KB)

/// Lock-free single-producer single-consumer ring buffer for interleaved stereo f32 frames.
pub struct SpscRingBuffer {
    buf: Box<[UnsafeCell<[f32; 2]>]>,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
    in_consumer: AtomicBool,
}

unsafe impl Send for SpscRingBuffer {}
unsafe impl Sync for SpscRingBuffer {}

impl SpscRingBuffer {
    pub fn new(capacity_power_of_two: usize) -> Self {
        assert!(capacity_power_of_two.is_power_of_two());
        let mut vec = Vec::with_capacity(capacity_power_of_two);
        for _ in 0..capacity_power_of_two {
            vec.push(UnsafeCell::new([0.0, 0.0]));
        }
        Self {
            buf: vec.into_boxed_slice(),
            mask: capacity_power_of_two - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            in_consumer: AtomicBool::new(false),
        }
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn len(&self) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Acquire);
        tail.wrapping_sub(head)
    }

    pub fn available_write(&self) -> usize {
        self.capacity().saturating_sub(self.len())
    }

    /// Producer only: pushes up to `frames.len()` frames, returns count pushed.
    pub fn push_stereo(&self, frames: &[[f32; 2]]) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Relaxed);
        let free = self.buf.len() - tail.wrapping_sub(head);
        let to_write = frames.len().min(free);
        for (i, &frame) in frames[..to_write].iter().enumerate() {
            let idx = tail.wrapping_add(i) & self.mask;
            unsafe {
                *self.buf[idx].get() = frame;
            }
        }
        self.tail.store(tail.wrapping_add(to_write), Ordering::Release);
        to_write
    }

    /// Consumer only (real-time audio callback): pops up to `frames` stereo frames into `dst`.
    pub fn pop_stereo_slice(&self, dst: &mut [f32], frames: usize) -> usize {
        self.in_consumer.store(true, Ordering::Release);
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Relaxed);
        let avail = tail.wrapping_sub(head);
        let to_read = frames.min(avail).min(dst.len() / 2);
        for i in 0..to_read {
            let idx = head.wrapping_add(i) & self.mask;
            let frame = unsafe { *self.buf[idx].get() };
            dst[i * 2] = frame[0];
            dst[i * 2 + 1] = frame[1];
        }
        self.head.store(head.wrapping_add(to_read), Ordering::Release);
        self.in_consumer.store(false, Ordering::Release);
        to_read
    }

    /// Producer only: safely clears buffer while consumer is paused.
    pub fn clear_while_paused(&self) {
        let mut spins = 0;
        while self.in_consumer.load(Ordering::Acquire) && spins < 200 {
            std::thread::yield_now();
            spins += 1;
        }
        let tail = self.tail.load(Ordering::Relaxed);
        self.head.store(tail, Ordering::Release);
    }
}

enum AudioCmd {
    LoadAndPlay(PathBuf),
    SetPlaying(bool),
    Seek(f64),
    Stop,
}

#[derive(Clone, Debug)]
pub struct AudioSnapshot {
    pub is_playing: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub src_sample_rate: u32,
    pub device_sample_rate: u32,
    pub volume: f32,
    pub speed: f32,
    pub meter_rms: f32,
    pub track_finished_seq: u64,
    pub buffer_fill_ratio: f32,
    pub last_error: Option<String>,
}

struct SharedState {
    is_playing: Arc<AtomicBool>,
    volume_bits: Arc<AtomicU32>,
    speed_bits: Arc<AtomicU32>,
    meter_bits: Arc<AtomicU32>,
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    src_sample_rate: AtomicU32,
    device_sample_rate: AtomicU32,
    track_finished_seq: AtomicU64,
    last_error: Mutex<Option<String>>,
}

pub struct AudioEngine {
    tx: Sender<AudioCmd>,
    ring: Arc<SpscRingBuffer>,
    shared: Arc<SharedState>,
}

impl AudioEngine {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let ring = Arc::new(SpscRingBuffer::new(RING_CAPACITY_FRAMES));
        let shared = Arc::new(SharedState {
            is_playing: Arc::new(AtomicBool::new(false)),
            volume_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            speed_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            meter_bits: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            src_sample_rate: AtomicU32::new(0),
            device_sample_rate: AtomicU32::new(48_000),
            track_finished_seq: AtomicU64::new(0),
            last_error: Mutex::new(None),
        });

        let ring_bg = Arc::clone(&ring);
        let shared_bg = Arc::clone(&shared);

        std::thread::Builder::new()
            .name("picoplay-audio".to_string())
            .spawn(move || audio_thread_loop(rx, ring_bg, shared_bg))
            .ok();

        Self { tx, ring, shared }
    }

    pub fn play_track(&self, path: PathBuf) {
        let _ = self.tx.send(AudioCmd::LoadAndPlay(path));
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared.is_playing.store(playing, Ordering::Release);
        let _ = self.tx.send(AudioCmd::SetPlaying(playing));
    }

    pub fn seek_to(&self, secs: f64) {
        let ms = (secs.max(0.0) * 1000.0) as u64;
        self.shared.position_ms.store(ms, Ordering::Relaxed);
        let _ = self.tx.send(AudioCmd::Seek(secs));
    }

    pub fn stop(&self) {
        self.shared.is_playing.store(false, Ordering::Release);
        let _ = self.tx.send(AudioCmd::Stop);
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume_bits
            .store(volume.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
    }

    pub fn set_speed(&self, speed: f32) {
        self.shared
            .speed_bits
            .store(speed.clamp(0.5, 2.0).to_bits(), Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> AudioSnapshot {
        let is_playing = self.shared.is_playing.load(Ordering::Acquire);
        let pos_ms = self.shared.position_ms.load(Ordering::Relaxed);
        let dur_ms = self.shared.duration_ms.load(Ordering::Relaxed);
        let last_error = self
            .shared
            .last_error
            .lock()
            .ok()
            .and_then(|g| g.clone());

        AudioSnapshot {
            is_playing,
            position_secs: pos_ms as f64 / 1000.0,
            duration_secs: dur_ms as f64 / 1000.0,
            src_sample_rate: self.shared.src_sample_rate.load(Ordering::Relaxed),
            device_sample_rate: self.shared.device_sample_rate.load(Ordering::Relaxed),
            volume: f32::from_bits(self.shared.volume_bits.load(Ordering::Relaxed)),
            speed: f32::from_bits(self.shared.speed_bits.load(Ordering::Relaxed)),
            meter_rms: f32::from_bits(self.shared.meter_bits.load(Ordering::Relaxed)),
            track_finished_seq: self.shared.track_finished_seq.load(Ordering::Relaxed),
            buffer_fill_ratio: self.ring.len() as f32 / self.ring.capacity() as f32,
            last_error,
        }
    }
}

fn set_error(shared: &SharedState, err: Option<String>) {
    if let Ok(mut guard) = shared.last_error.lock() {
        *guard = err;
    }
}

fn audio_thread_loop(
    rx: Receiver<AudioCmd>,
    ring: Arc<SpscRingBuffer>,
    shared: Arc<SharedState>,
) {
    let mut session: Option<AudioDecoderSession> = None;
    let mut resampler = StreamingResampler::new();
    let mut decoded_stereo: Vec<[f32; 2]> = Vec::with_capacity(4096);
    let mut resampled_stereo: Vec<[f32; 2]> = Vec::with_capacity(4096);
    let mut pending: Vec<[f32; 2]> = Vec::with_capacity(4096);
    let mut pending_offset = 0usize;
    let mut eof_reached = false;

    #[cfg(target_os = "android")]
    let mut output: Option<output_android::AndroidAudioOutput> = None;

    loop {
        // Handle Android AAudio device disconnect (e.g. headphones plugged/unplugged).
        #[cfg(target_os = "android")]
        if let Some(ref out) = output {
            if out.is_disconnected() {
                output = None;
            }
        }

        // Drain commands without blocking when actively decoding.
        let cmd = if session.is_some() && shared.is_playing.load(Ordering::Acquire) && !eof_reached {
            rx.try_recv().ok()
        } else {
            rx.recv_timeout(Duration::from_millis(60)).ok()
        };

        if let Some(cmd) = cmd {
            match cmd {
                AudioCmd::LoadAndPlay(path) => {
                    shared.is_playing.store(false, Ordering::Release);
                    ring.clear_while_paused();
                    pending.clear();
                    pending_offset = 0;
                    resampler.reset();
                    eof_reached = false;
                    set_error(&shared, None);

                    #[cfg(target_os = "android")]
                    if output.is_none() {
                        match output_android::AndroidAudioOutput::open(
                            Arc::clone(&ring),
                            Arc::clone(&shared.is_playing),
                            Arc::clone(&shared.volume_bits),
                            Arc::clone(&shared.meter_bits),
                        ) {
                            Ok(o) => {
                                shared
                                    .device_sample_rate
                                    .store(o.sample_rate(), Ordering::Relaxed);
                                output = Some(o);
                            }
                            Err(e) => {
                                set_error(&shared, Some(e));
                            }
                        }
                    }

                    match AudioDecoderSession::open(&path) {
                        Ok(dec) => {
                            shared
                                .src_sample_rate
                                .store(dec.sample_rate(), Ordering::Relaxed);
                            shared
                                .duration_ms
                                .store((dec.duration_secs() * 1000.0) as u64, Ordering::Relaxed);
                            shared.position_ms.store(0, Ordering::Relaxed);
                            session = Some(dec);
                            shared.is_playing.store(true, Ordering::Release);
                            #[cfg(target_os = "android")]
                            {
                                if let Some(ref out) = output {
                                    out.set_active(true);
                                }
                                crate::android::set_wake_lock(true);
                            }
                        }
                        Err(e) => {
                            session = None;
                            set_error(&shared, Some(e));
                            #[cfg(target_os = "android")]
                            crate::android::set_wake_lock(false);
                        }
                    }
                }
                AudioCmd::SetPlaying(playing) => {
                    #[cfg(target_os = "android")]
                    {
                        if playing && output.is_none() && session.is_some() {
                            if let Ok(o) = output_android::AndroidAudioOutput::open(
                                Arc::clone(&ring),
                                Arc::clone(&shared.is_playing),
                                Arc::clone(&shared.volume_bits),
                                Arc::clone(&shared.meter_bits),
                            ) {
                                shared
                                    .device_sample_rate
                                    .store(o.sample_rate(), Ordering::Relaxed);
                                output = Some(o);
                            }
                        }
                        if let Some(ref out) = output {
                            out.set_active(playing);
                        }
                        crate::android::set_wake_lock(playing && session.is_some());
                    }
                    let _ = playing;
                }
                AudioCmd::Seek(secs) => {
                    if let Some(ref mut dec) = session {
                        let was_playing = shared.is_playing.load(Ordering::Acquire);
                        shared.is_playing.store(false, Ordering::Release);
                        ring.clear_while_paused();
                        pending.clear();
                        pending_offset = 0;
                        resampler.reset();
                        eof_reached = false;
                        match dec.seek(secs) {
                            Ok(actual) => {
                                shared
                                    .position_ms
                                    .store((actual * 1000.0) as u64, Ordering::Relaxed);
                            }
                            Err(e) => {
                                set_error(&shared, Some(e));
                            }
                        }
                        shared.is_playing.store(was_playing, Ordering::Release);
                    }
                }
                AudioCmd::Stop => {
                    shared.is_playing.store(false, Ordering::Release);
                    ring.clear_while_paused();
                    pending.clear();
                    pending_offset = 0;
                    session = None;
                    eof_reached = false;
                    shared.position_ms.store(0, Ordering::Relaxed);
                    #[cfg(target_os = "android")]
                    {
                        if let Some(ref out) = output {
                            out.set_active(false);
                        }
                        crate::android::set_wake_lock(false);
                    }
                }
            }
            continue;
        }

        // Reopen AAudio output if disconnected while playing.
        #[cfg(target_os = "android")]
        if output.is_none() && session.is_some() && shared.is_playing.load(Ordering::Acquire) {
            if let Ok(o) = output_android::AndroidAudioOutput::open(
                Arc::clone(&ring),
                Arc::clone(&shared.is_playing),
                Arc::clone(&shared.volume_bits),
                Arc::clone(&shared.meter_bits),
            ) {
                shared
                    .device_sample_rate
                    .store(o.sample_rate(), Ordering::Relaxed);
                output = Some(o);
            }
        }

        if !shared.is_playing.load(Ordering::Acquire) {
            continue;
        }

        // Desktop simulation drain (so playback state progresses even when testing on desktop without AAudio).
        #[cfg(not(target_os = "android"))]
        if ring.len() > RING_CAPACITY_FRAMES / 2 {
            let mut sink = [0.0f32; 2048];
            let _ = ring.pop_stereo_slice(&mut sink, 1024);
            std::thread::sleep(Duration::from_millis(20));
        }

        // Push any pending resampled frames first.
        if pending_offset < pending.len() {
            let pushed = ring.push_stereo(&pending[pending_offset..]);
            pending_offset += pushed;
            if pending_offset < pending.len() {
                std::thread::sleep(Duration::from_millis(8));
                continue;
            }
            pending.clear();
            pending_offset = 0;
        }

        if eof_reached {
            if ring.len() == 0 {
                eof_reached = false;
                session = None;
                shared.is_playing.store(false, Ordering::Release);
                shared.track_finished_seq.fetch_add(1, Ordering::Release);
                #[cfg(target_os = "android")]
                crate::android::set_wake_lock(false);
            } else {
                std::thread::sleep(Duration::from_millis(15));
            }
            continue;
        }

        if ring.available_write() < 2048 {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }

        if let Some(ref mut dec) = session {
            match dec.decode_next_stereo(&mut decoded_stereo) {
                DecodeOutcome::Frames => {
                    let dst_rate = shared.device_sample_rate.load(Ordering::Relaxed).max(8_000);
                    let speed = f32::from_bits(shared.speed_bits.load(Ordering::Relaxed));
                    resampler.process(
                        &decoded_stereo,
                        dec.sample_rate(),
                        dst_rate,
                        speed,
                        &mut resampled_stereo,
                    );

                    // Account for audio buffered in the ring so displayed time matches speaker output.
                    let buffered_secs = ring.len() as f64 / dst_rate as f64;
                    let display_pos = (dec.position_secs() - buffered_secs).max(0.0);
                    shared
                        .position_ms
                        .store((display_pos * 1000.0) as u64, Ordering::Relaxed);

                    let pushed = ring.push_stereo(&resampled_stereo);
                    if pushed < resampled_stereo.len() {
                        pending.extend_from_slice(&resampled_stereo[pushed..]);
                        pending_offset = 0;
                    }
                }
                DecodeOutcome::Eof => {
                    eof_reached = true;
                }
                DecodeOutcome::Error(e) => {
                    set_error(&shared, Some(e));
                    eof_reached = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_spsc_ring_buffer_concurrent() {
        let ring = Arc::new(SpscRingBuffer::new(1024));
        let ring_p = Arc::clone(&ring);
        let ring_c = Arc::clone(&ring);

        let producer = std::thread::spawn(move || {
            let mut total = 0usize;
            let batch = [[1.0f32, -1.0f32]; 37];
            while total < 10_000 {
                let want = (10_000 - total).min(batch.len());
                let pushed = ring_p.push_stereo(&batch[..want]);
                total += pushed;
                if pushed == 0 {
                    std::thread::yield_now();
                }
            }
            total
        });

        let consumer = std::thread::spawn(move || {
            let mut total = 0usize;
            let mut buf = [0.0f32; 64];
            while total < 10_000 {
                let got = ring_c.pop_stereo_slice(&mut buf, 32);
                for s in &buf[..got * 2] {
                    assert!((*s - 1.0).abs() < 1e-6 || (*s + 1.0).abs() < 1e-6);
                }
                total += got;
                if got == 0 {
                    std::thread::yield_now();
                }
            }
            total
        });

        assert_eq!(producer.join().unwrap(), 10_000);
        assert_eq!(consumer.join().unwrap(), 10_000);
    }
}
