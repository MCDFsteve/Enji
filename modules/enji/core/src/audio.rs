//! Playback on a thread of its own, which owns the audio output. A song
//! plays while it downloads: reading waits for the bytes not here yet. The
//! thread reports where the song is and when it has ended.

#[path = "loudness.rs"]
pub(crate) mod loudness;
pub(crate) mod av3a;

use crate::beats::{Beat, Beats};
#[cfg(target_os = "android")]
use crate::android_audio;
#[cfg(target_os = "ios")]
use crate::ios_audio::Output;
#[cfg(target_os = "tvos")]
use crate::tv_audio::Output;
#[cfg(target_os = "android")]
use crate::usb_audio::{Exclusive, Plugged};
#[cfg(target_os = "watchos")]
use crate::watch_audio::Output;
use rodio::{Sink, Source};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{CodecParameters, Decoder as Codec, DecoderOptions},
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
    units::Time,
};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc, Arc, Condvar, Mutex, OnceLock, TryLockError,
    },
    time::{Duration, Instant},
};

/// How often a USB DAC is looked for, while one is wanted.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// How loud the music being played is: the RMS of the samples decoded
/// last, from 0 to about 1, and of their low end (below about 150 Hz,
/// where the drums are). Kept as the bits of an `f32`, read by plugins.
static LEVEL: AtomicU32 = AtomicU32::new(0);
static BASS: AtomicU32 = AtomicU32::new(0);

/// Whether anything listens for the beat: finding it takes some work.
static FOLLOW_BEAT: AtomicBool = AtomicBool::new(false);
/// Beats told so far, and the last one's strength and tempo as the bits of
/// an `f32`.
static BEATS: AtomicU32 = AtomicU32::new(0);
static BEAT_STRENGTH: AtomicU32 = AtomicU32::new(0);
static BEAT_BPM: AtomicU32 = AtomicU32::new(0);
/// How long before the beat lands it is told: for a pulse to rise to its
/// peak on the beat, after the way through a plugin to the screen.
const BEAT_LEAD: f64 = 0.12;

/// Find the beat of what plays, or stop.
pub fn follow_beat(on: bool) {
    let prev = FOLLOW_BEAT.swap(on, Ordering::AcqRel);
    if on {
        let tap = beat_tap();
        if !prev {
            tap.wake();
        }
    } else if prev
        && let Some(tap) = BEAT_TAP.get()
    {
        tap.wake();
    }
}

/// How many beats were told so far, and the last one.
pub fn beat() -> (u32, Beat) {
    let beat = Beat {
        strength: f32::from_bits(BEAT_STRENGTH.load(Ordering::Relaxed)),
        bpm: f32::from_bits(BEAT_BPM.load(Ordering::Relaxed)),
    };
    (BEATS.load(Ordering::Relaxed), beat)
}

/// The loudness of the music being played and of its low end, before the
/// volume.
pub fn levels() -> (f32, f32) {
    (f32::from_bits(LEVEL.load(Ordering::Relaxed)), f32::from_bits(BASS.load(Ordering::Relaxed)))
}

/// Mono frames kept between the real-time callback and the beat analyzer
/// thread: about 0.68 s at 96 kHz. A full ring drops new samples rather than
/// blocking the callback.
const BEAT_RING_LEN: usize = 1 << 16;
const BEAT_RING_MASK: usize = BEAT_RING_LEN - 1;

/// Rate and seek/song generation of the samples the callback is producing.
/// The analyzer starts a fresh tempo read when either changes.
static PLAYBACK_RATE: AtomicU32 = AtomicU32::new(44_100);
static BEAT_GENERATION: AtomicU64 = AtomicU64::new(0);

struct BeatTap {
    /// Packed `(generation as u32) << 32 | f32 bits` per mono sample.
    slots: Box<[AtomicU64]>,
    write: AtomicU64,
    read: AtomicU64,
    wake: Condvar,
    wake_lock: Mutex<u64>,
}

impl BeatTap {
    fn new() -> Self {
        let slots = (0..BEAT_RING_LEN)
            .map(|_| AtomicU64::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            slots,
            write: AtomicU64::new(0),
            read: AtomicU64::new(0),
            wake: Condvar::new(),
            wake_lock: Mutex::new(0),
        }
    }

    /// Called from the real-time callback: never blocks or allocates.
    fn push(&self, generation: u64, sample: f32) {
        let write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        if write.wrapping_sub(read) >= BEAT_RING_LEN as u64 {
            return;
        }
        let slot = (write as usize) & BEAT_RING_MASK;
        let packed = ((generation & 0xffff_ffff) << 32) | u64::from(sample.to_bits());
        self.slots[slot].store(packed, Ordering::Relaxed);
        self.write.store(write.wrapping_add(1), Ordering::Release);
    }

    fn wake(&self) {
        let mut seq = self.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
        *seq = seq.wrapping_add(1);
        self.wake.notify_all();
    }

    #[cfg(test)]
    fn wake_count(&self) -> u64 {
        *self.wake_lock.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static BEAT_TAP: OnceLock<Arc<BeatTap>> = OnceLock::new();

fn beat_tap() -> &'static Arc<BeatTap> {
    BEAT_TAP.get_or_init(|| {
        let tap = Arc::new(BeatTap::new());
        let worker = Arc::clone(&tap);
        let _ = std::thread::Builder::new()
            .name("enji-beats".into())
            .spawn(move || run_beat_tap(worker));
        tap
    })
}

/// Called from the real-time callback. The ring itself is created ahead of
/// time by [`follow_beat`] so this never allocates or spawns anything.
fn beat_tap_push(generation: u64, sample: f32) {
    if FOLLOW_BEAT.load(Ordering::Relaxed)
        && let Some(tap) = BEAT_TAP.get()
    {
        tap.push(generation, sample);
    }
}

/// Drains playback-paced mono samples and runs the beat analysis off the
/// real-time thread. Publishes beats through the same atomics plugins read.
fn run_beat_tap(tap: Arc<BeatTap>) {
    let mut state: Option<(u64, u32, Beats)> = None;
    let mut seen = 0u64;
    loop {
        if FOLLOW_BEAT.load(Ordering::Acquire) {
            let generation = BEAT_GENERATION.load(Ordering::Acquire);
            let rate = PLAYBACK_RATE.load(Ordering::Acquire);
            if state.as_ref().is_none_or(|(at_generation, at_rate, _)| {
                *at_generation != generation || *at_rate != rate
            }) {
                state = Some((generation, rate, Beats::new(rate.max(1), BEAT_LEAD)));
            }
            let write = tap.write.load(Ordering::Acquire);
            let mut read = tap.read.load(Ordering::Relaxed);
            let drained = read != write;
            while read != write {
                let slot = (read as usize) & BEAT_RING_MASK;
                let packed = tap.slots[slot].load(Ordering::Relaxed);
                read = read.wrapping_add(1);
                if (packed >> 32) as u32 != generation as u32 {
                    continue;
                }
                let sample = f32::from_bits(packed as u32);
                if let Some((_, _, beats)) = state.as_mut()
                    && let Some(beat) = beats.hear(sample)
                {
                    BEAT_STRENGTH.store(beat.strength.to_bits(), Ordering::Relaxed);
                    BEAT_BPM.store(beat.bpm.to_bits(), Ordering::Relaxed);
                    BEATS.fetch_add(1, Ordering::Relaxed);
                }
            }
            tap.read.store(read, Ordering::Release);
            let guard = tap.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
            // Follow playback closely while samples flow; while paused or idle,
            // sleep longer instead of waking 125 times a second.
            let wait = if drained { Duration::from_millis(8) } else { Duration::from_millis(100) };
            drop(tap.wake.wait_timeout(guard, wait));
        } else {
            state = None;
            let write = tap.write.load(Ordering::Acquire);
            tap.read.store(write, Ordering::Release);
            let guard = tap.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
            if *guard != seen {
                seen = *guard;
                continue;
            }
            seen = *guard;
            drop(tap.wake.wait(guard));
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod desktop {
    use super::Command;
    use rodio::{
        cpal::{
            self,
            traits::{DeviceTrait, HostTrait, StreamTrait},
            FromSample, SampleFormat, SampleRate, SizedSample, Stream, SupportedStreamConfig,
        },
        dynamic_mixer::{self, DynamicMixer, DynamicMixerController},
    };
    use std::{
        sync::{
            atomic::{AtomicBool, AtomicU64, Ordering},
            mpsc, Arc, Mutex,
        },
        time::{Duration, Instant},
    };

    /// Shared flags updated from `bern::audio_output::subscribe`'s callback thread.
    pub(super) struct RouteEvents {
        pub(super) default_changed: AtomicBool,
        pub(super) list_changed: AtomicBool,
        pub(super) last_default_name: Mutex<Option<String>>,
        pub(super) callback_generation: AtomicU64,
    }

    impl RouteEvents {
        pub(super) fn new(initial_generation: u64) -> Self {
            Self {
                default_changed: AtomicBool::new(false),
                list_changed: AtomicBool::new(false),
                last_default_name: Mutex::new(None),
                callback_generation: AtomicU64::new(initial_generation),
            }
        }
    }

    /// A self-managed desktop `cpal` output stream feeding a `rodio` mixer.
    /// Unlike `rodio::OutputStream::try_default()`, stream errors are captured
    /// and reported immediately to the audio thread for automatic recovery.
    pub(super) struct Shared {
        controller: Arc<DynamicMixerController<f32>>,
        active: Arc<AtomicBool>,
        broken: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
        seeking: Arc<AtomicBool>,
        device_name: Option<String>,
        channels: u16,
        sample_rate: u32,
        sample_format: SampleFormat,
        opened_at: Instant,
        from_recovery: bool,
        stream: Option<Stream>,
    }

    impl Drop for Shared {
        fn drop(&mut self) {
            // Mark inactive before closing the OS stream so any late error
            // callback triggered by teardown cannot spuriously wake the loop.
            self.active.store(false, Ordering::Release);
            self.stream.take();
        }
    }

    impl Shared {
        pub(super) fn open(wake: mpsc::Sender<Command>, from_recovery: bool) -> Result<Self, String> {
            let device = cpal::default_host()
                .default_output_device()
                .ok_or_else(|| "没有可用的音频输出设备".to_string())?;
            let device_name = device.name().ok();
            let default_config = device
                .default_output_config()
                .map_err(|e| format!("无法获取默认音频输出配置：{e}"))?;

            match open_with_format(&device, default_config, device_name.clone(), wake.clone(), from_recovery) {
                Ok(shared) => Ok(shared),
                Err(original_err) => {
                    let candidates = supported_output_formats(&device).map_err(|_| original_err.clone())?;
                    for format in candidates {
                        if let Ok(shared) = open_with_format(&device, format, device_name.clone(), wake.clone(), from_recovery) {
                            return Ok(shared);
                        }
                    }
                    Err(original_err)
                }
            }
        }

        pub(super) fn add_track(&self, track: super::TrackQueue) {
            self.controller.add(track);
        }

        pub(super) fn is_broken(&self) -> bool {
            self.broken.load(Ordering::Acquire)
        }

        pub(super) fn set_muted(&self, on: bool) {
            self.muted.store(on, Ordering::Release);
        }

        pub(super) fn set_seeking(&self, on: bool) {
            self.seeking.store(on, Ordering::Release);
        }

        pub(super) fn matches_recovered_default(&self, reported_name: Option<&str>) -> bool {
            if !self.from_recovery || self.opened_at.elapsed() > Duration::from_secs(2) {
                return false;
            }
            let Some(reported_name) = reported_name else {
                // Linux PulseAudio/PipeWire does not populate a friendly device
                // name and cpal often reports `"default"`; always rebuild there.
                return false;
            };
            if self.device_name.as_deref() != Some(reported_name) {
                return false;
            }
            let Some(device) = cpal::default_host().default_output_device() else {
                return false;
            };
            if device.name().ok().as_deref() != Some(reported_name) {
                return false;
            }
            match device.default_output_config() {
                Ok(config) => {
                    config.channels() == self.channels
                        && config.sample_rate().0 == self.sample_rate
                        && config.sample_format() == self.sample_format
                }
                Err(_) => false,
            }
        }
    }

    pub(super) fn has_default_output_device() -> bool {
        cpal::default_host().default_output_device().is_some()
    }

    struct StreamSharedState {
        mixer: Arc<Mutex<Option<DynamicMixer<f32>>>>,
        active: Arc<AtomicBool>,
        broken: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
        seeking: Arc<AtomicBool>,
        wake: mpsc::Sender<Command>,
        seek_drain_samples: usize,
    }

    fn build_typed_stream<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        state: StreamSharedState,
    ) -> Result<Stream, cpal::BuildStreamError>
    where
        T: SizedSample + FromSample<f32>,
    {
        let mixer_data = Arc::clone(&state.mixer);
        let broken_data = Arc::clone(&state.broken);
        let muted_data = Arc::clone(&state.muted);

        let mixer_err = state.mixer;
        let active_err = state.active;
        let broken_err = state.broken;
        let seeking_err = state.seeking;
        let wake_err = state.wake;
        let seek_drain_samples = state.seek_drain_samples;

        device.build_output_stream::<T, _, _>(
            config,
            move |data, _| {
                if broken_data.load(Ordering::Acquire) {
                    data.fill(T::EQUILIBRIUM);
                    if let Ok(mut guard) = mixer_data.try_lock() {
                        guard.take();
                    }
                    return;
                }
                let muted = muted_data.load(Ordering::Acquire);
                if let Ok(mut guard) = mixer_data.try_lock() {
                    if let Some(rx) = guard.as_mut() {
                        for sample in data.iter_mut() {
                            let next = rx.next();
                            *sample = if muted {
                                T::EQUILIBRIUM
                            } else {
                                match next {
                                    Some(value) if value.is_finite() => {
                                        <T as cpal::Sample>::from_sample(value)
                                    }
                                    _ => T::EQUILIBRIUM,
                                }
                            };
                        }
                    } else {
                        data.fill(T::EQUILIBRIUM);
                    }
                } else {
                    data.fill(T::EQUILIBRIUM);
                }
            },
            move |err| {
                if !active_err.load(Ordering::Acquire) {
                    return;
                }
                if !broken_err.swap(true, Ordering::AcqRel) {
                    eprintln!("enji-audio: output stream error: {err}");
                    if seeking_err.load(Ordering::Acquire)
                        && let Ok(mut guard) = mixer_err.try_lock()
                    {
                        if let Some(rx) = guard.as_mut() {
                            for _ in 0..seek_drain_samples {
                                if !seeking_err.load(Ordering::Acquire) {
                                    break;
                                }
                                let _ = rx.next();
                            }
                        }
                        guard.take();
                    }
                    let _ = wake_err.send(Command::RouteChanged);
                }
            },
            None,
        )
    }

    fn open_with_format(
        device: &cpal::Device,
        format: SupportedStreamConfig,
        device_name: Option<String>,
        wake: mpsc::Sender<Command>,
        from_recovery: bool,
    ) -> Result<Shared, String> {
        let channels = format.channels();
        let sample_rate = format.sample_rate().0;
        let sample_format = format.sample_format();
        let config = format.config();

        let (controller, mixer_rx) = dynamic_mixer::mixer::<f32>(channels, sample_rate);
        let active = Arc::new(AtomicBool::new(true));
        let broken = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        let seeking = Arc::new(AtomicBool::new(false));
        let seek_drain_samples = ((sample_rate / 100).max(1) as usize)
            .saturating_mul(usize::from(channels.max(1)))
            .max(64);
        let state = StreamSharedState {
            mixer: Arc::new(Mutex::new(Some(mixer_rx))),
            active: Arc::clone(&active),
            broken: Arc::clone(&broken),
            muted: Arc::clone(&muted),
            seeking: Arc::clone(&seeking),
            wake,
            seek_drain_samples,
        };

        let stream = match sample_format {
            SampleFormat::F32 => build_typed_stream::<f32>(device, &config, state),
            SampleFormat::F64 => build_typed_stream::<f64>(device, &config, state),
            SampleFormat::I8 => build_typed_stream::<i8>(device, &config, state),
            SampleFormat::I16 => build_typed_stream::<i16>(device, &config, state),
            SampleFormat::I32 => build_typed_stream::<i32>(device, &config, state),
            SampleFormat::I64 => build_typed_stream::<i64>(device, &config, state),
            SampleFormat::U8 => build_typed_stream::<u8>(device, &config, state),
            SampleFormat::U16 => build_typed_stream::<u16>(device, &config, state),
            SampleFormat::U32 => build_typed_stream::<u32>(device, &config, state),
            SampleFormat::U64 => build_typed_stream::<u64>(device, &config, state),
            _ => return Err("不支持的音频输出样本格式".to_string()),
        }
        .map_err(|e| format!("无法创建音频输出流：{e}"))?;

        stream
            .play()
            .map_err(|e| format!("无法启动音频输出流：{e}"))?;

        Ok(Shared {
            controller,
            active,
            broken,
            muted,
            seeking,
            device_name,
            channels,
            sample_rate,
            sample_format,
            opened_at: Instant::now(),
            from_recovery,
            stream: Some(stream),
        })
    }

    fn supported_output_formats(
        device: &cpal::Device,
    ) -> Result<Vec<SupportedStreamConfig>, cpal::SupportedStreamConfigsError> {
        const HZ_44100: SampleRate = SampleRate(44_100);
        let mut supported: Vec<_> = device.supported_output_configs()?.collect();
        supported.sort_by(|a, b| b.cmp_default_heuristics(a));
        let mut formats = Vec::new();
        for range in supported {
            let max_rate = range.max_sample_rate();
            let min_rate = range.min_sample_rate();
            formats.push(range.with_max_sample_rate());
            if HZ_44100 < max_rate && HZ_44100 > min_rate {
                formats.push(range.with_sample_rate(HZ_44100));
            }
            if min_rate != max_rate {
                formats.push(range.with_sample_rate(min_rate));
            }
        }
        Ok(formats)
    }
}

/// The system's audio output on desktop platforms (macOS / Windows / Linux),
/// following system default device switches and recovering from disconnects.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
struct Output {
    shared: Option<desktop::Shared>,
    wake: mpsc::Sender<Command>,
    events: Arc<desktop::RouteEvents>,
    _subscription: bern::audio_output::Subscription,
    seen_generation: u64,
    pending_generation: Option<u64>,
    missing: bool,
    recover_next: bool,
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl Output {
    fn open_desktop(wake: mpsc::Sender<Command>) -> Self {
        let initial_gen = bern::audio_output::generation();
        let events = Arc::new(desktop::RouteEvents::new(initial_gen));
        let events_cb = Arc::clone(&events);
        let wake_cb = wake.clone();
        let subscription = bern::audio_output::subscribe(move |change| {
            match change.reason {
                bern::audio_output::ChangeReason::DefaultDeviceChanged => {
                    *events_cb
                        .last_default_name
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = change.device_name.clone();
                    events_cb.default_changed.store(true, Ordering::Release);
                }
                bern::audio_output::ChangeReason::DeviceListChanged => {
                    events_cb.list_changed.store(true, Ordering::Release);
                }
            }
            events_cb
                .callback_generation
                .store(bern::audio_output::generation(), Ordering::Release);
            let _ = wake_cb.send(Command::RouteChanged);
        });
        let seen_generation = bern::audio_output::generation();
        Self {
            shared: None,
            wake,
            events,
            _subscription: subscription,
            seen_generation,
            pending_generation: None,
            missing: false,
            recover_next: false,
        }
    }

    fn share(&mut self) -> Result<&desktop::Shared, String> {
        if self.shared.as_ref().is_some_and(desktop::Shared::is_broken) {
            self.shared = None;
        }
        if self.shared.is_none() {
            let from_recovery = std::mem::replace(&mut self.recover_next, false);
            let opened = desktop::Shared::open(self.wake.clone(), from_recovery)?;
            self.shared = Some(opened);
            self.missing = false;
        }
        Ok(self.shared.as_ref().expect("opened above"))
    }

    /// Attaches a decoded track of `(channels, rate)` to this output after
    /// `configure` populates the sink, so the mixer never sees an empty queue.
    fn attach_track(
        &mut self,
        channels: u16,
        rate: u32,
        configure: impl FnOnce(&Sink, bool),
    ) -> Result<Sink, String> {
        let shared = self.share()?;
        let (sink, queue) = Sink::new_idle();
        configure(&sink, false);
        shared.add_track(TrackQueue::new(queue, channels, rate));
        Ok(sink)
    }

    fn moved(&mut self) -> bool {
        let broken = self.is_broken();
        let default_changed = self.events.default_changed.swap(false, Ordering::AcqRel);
        let list_changed = self.events.list_changed.swap(false, Ordering::AcqRel);
        let current_gen = bern::audio_output::generation();
        let cb_gen = self.events.callback_generation.load(Ordering::Acquire);
        let mut fallback_gen_changed = false;
        if current_gen != self.seen_generation {
            if cb_gen >= current_gen {
                self.seen_generation = current_gen;
                self.pending_generation = None;
            } else if self.pending_generation == Some(current_gen) {
                // Generation advanced without our subscriber callback catching
                // up across checks; fall back to rebuilding the route.
                self.seen_generation = current_gen;
                self.pending_generation = None;
                fallback_gen_changed = true;
            } else {
                self.pending_generation = Some(current_gen);
            }
        } else {
            self.pending_generation = None;
        }

        if broken {
            self.recover_next = true;
            return true;
        }

        if default_changed || fallback_gen_changed {
            let reported_name = self
                .events
                .last_default_name
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if default_changed
                && !fallback_gen_changed
                && self
                    .shared
                    .as_ref()
                    .is_some_and(|shared| shared.matches_recovered_default(reported_name.as_deref()))
            {
                return false;
            }
            self.recover_next = false;
            return true;
        }

        // While waiting for an output device after all devices were removed,
        // either a device-list event or the periodic `LOOK_AGAIN` check
        // triggers recovery as soon as a default device reappears.
        if self.shared.is_none() && (list_changed || self.missing) && desktop::has_default_output_device() {
            self.recover_next = true;
            return true;
        }

        false
    }

    fn release(&mut self) {
        self.shared = None;
    }

    fn refresh_before_play(&mut self) {
        let default_changed = self.events.default_changed.swap(false, Ordering::AcqRel);
        self.events.list_changed.store(false, Ordering::Release);
        let current_gen = bern::audio_output::generation();
        if current_gen != self.seen_generation
            && self.events.callback_generation.load(Ordering::Acquire) >= current_gen
        {
            self.seen_generation = current_gen;
            self.pending_generation = None;
        }
        if self.is_broken() || default_changed {
            self.release();
        }
    }

    fn mark_missing(&mut self, missing: bool) {
        self.missing = missing;
    }

    fn is_broken(&self) -> bool {
        self.shared.as_ref().is_some_and(desktop::Shared::is_broken)
    }

    fn set_seeking(&self, on: bool) {
        if let Some(shared) = &self.shared {
            shared.set_seeking(on);
        }
    }

    fn mute(&self, on: bool) {
        if let Some(shared) = &self.shared {
            shared.set_muted(on);
        }
    }

    fn can_suspend_on_output_error(&self) -> bool {
        true
    }
}

/// The system's audio output on non-desktop, non-mobile targets, as rodio plays through it.
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios",
    target_os = "tvos",
    target_os = "watchos"
)))]
struct Shared {
    _stream: rodio::OutputStream,
    handle: rodio::OutputStreamHandle,
}

/// Where a song plays. A DAC of its own leaves no room for the shared
/// output, which would keep it mixing.
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "tvos",
    target_os = "watchos"
)))]
struct Output {
    #[cfg(target_os = "android")]
    shared: Option<android_audio::Shared>,
    #[cfg(not(target_os = "android"))]
    shared: Option<Shared>,
    /// A USB DAC is to be used alone.
    #[cfg(target_os = "android")]
    wanted: bool,
    /// The USB output plugged in, while `wanted`.
    #[cfg(target_os = "android")]
    usb: Option<Plugged>,
    #[cfg(target_os = "android")]
    exclusive: Option<Exclusive>,
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "tvos",
    target_os = "watchos"
)))]
impl Output {
    fn open() -> Result<Output, String> {
        let mut output = Output {
            shared: None,
            #[cfg(target_os = "android")]
            wanted: false,
            #[cfg(target_os = "android")]
            usb: None,
            #[cfg(target_os = "android")]
            exclusive: None,
        };
        output.share()?;
        Ok(output)
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios",
    target_os = "tvos",
    target_os = "watchos"
)))]
impl Output {
    /// The shared output, opened if it is not.
    fn share(&mut self) -> Result<&rodio::OutputStreamHandle, String> {
        if self.shared.is_none() {
            let (_stream, handle) = rodio::OutputStream::try_default().map_err(|e| e.to_string())?;
            self.shared = Some(Shared { _stream, handle });
        }
        Ok(&self.shared.as_ref().expect("opened above").handle)
    }

    /// Attaches a decoded track of `(channels, rate)` to the default stream.
    fn attach_track(
        &mut self,
        channels: u16,
        rate: u32,
        configure: impl FnOnce(&Sink, bool),
    ) -> Result<Sink, String> {
        let handle = self.share()?;
        let (sink, queue) = Sink::new_idle();
        configure(&sink, false);
        handle
            .play_raw(TrackQueue::new(queue, channels, rate))
            .map_err(|e| e.to_string())?;
        Ok(sink)
    }
}

/// Elsewhere no app can have a USB DAC to itself.
#[cfg(not(target_os = "android"))]
impl Output {
    fn set_exclusive(&mut self, _: bool) -> bool {
        false
    }
    fn bit_perfect(&self) -> bool { false }
    fn report(&self, _: &mut Status, _: bool) {}
}

#[cfg(not(any(
    target_os = "android",
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
)))]
impl Output {
    fn moved(&mut self) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl Output {
    fn release(&mut self) {}
    fn refresh_before_play(&mut self) {}
    fn mark_missing(&mut self, _: bool) {}
    fn is_broken(&self) -> bool { false }
    fn set_seeking(&self, _: bool) {}
    fn can_suspend_on_output_error(&self) -> bool { false }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Output {
    fn rest(&self) {}
    fn wake(&self) -> bool { true }
}

#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
)))]
impl Output {
    fn mute(&self, _: bool) {}
}

#[cfg(target_os = "android")]
impl Output {
    /// The shared output, opened if it is not.
    fn share(&mut self) -> Result<&android_audio::Shared, String> {
        if self.shared.is_none() {
            self.shared = Some(android_audio::Shared::open()?);
        }
        Ok(self.shared.as_ref().expect("opened above"))
    }

    /// Attaches a decoded track: on the USB DAC if it can take `rate`,
    /// otherwise on the shared `AudioTrack`.
    fn attach_track(
        &mut self,
        channels: u16,
        rate: u32,
        configure: impl FnOnce(&Sink, bool),
    ) -> Result<Sink, String> {
        if self.ensure_exclusive(rate) {
            let exclusive = self.exclusive.as_ref().expect("opened above");
            let (sink, queue) = Sink::new_idle();
            configure(&sink, exclusive.bit_perfect());
            exclusive.add_track(TrackQueue::new(queue, channels, rate));
            return Ok(sink);
        }
        let shared = self.share()?;
        let (sink, queue) = Sink::new_idle();
        configure(&sink, false);
        shared.add_track(TrackQueue::new(queue, channels, rate));
        Ok(sink)
    }

    fn ensure_exclusive(&mut self, rate: u32) -> bool {
        if self.exclusive.as_ref().is_some_and(|open| open.lost() || open.rate() != rate) {
            self.exclusive = None;
        }
        if self.exclusive.is_none() {
            self.usb = if self.wanted { Plugged::find() } else { None };
            let Some(usb) = self.usb.as_ref().filter(|usb| usb.takes(rate)) else {
                return false;
            };
            // While the shared output plays, the DAC keeps mixing.
            self.shared = None;
            self.exclusive = Exclusive::open(usb, rate);
        }
        self.exclusive.is_some()
    }

    /// Whether what plays should move for this.
    fn set_exclusive(&mut self, on: bool) -> bool {
        self.wanted = on;
        self.usb = if on { Plugged::find() } else { None };
        self.exclusive.take().is_some() || self.usb.is_some()
    }

    /// Whether what plays should move: its DAC went, or one came.
    fn moved(&mut self) -> bool {
        if !self.wanted {
            return false;
        }
        let found = Plugged::find();
        let changed = self.usb.as_ref().map(Plugged::id) != found.as_ref().map(Plugged::id);
        self.usb = found;
        let moved = changed || self.exclusive.as_ref().is_some_and(Exclusive::lost);
        if moved {
            self.exclusive = None;
        }
        moved
    }

    fn bit_perfect(&self) -> bool {
        self.exclusive.as_ref().is_some_and(Exclusive::bit_perfect)
    }

    fn rest(&self) {
        self.exclusive.iter().for_each(Exclusive::rest);
        self.shared.iter().for_each(android_audio::Shared::rest);
    }

    fn wake(&self) -> bool {
        if let Some(exclusive) = &self.exclusive {
            return exclusive.wake();
        }
        self.shared.as_ref().is_none_or(android_audio::Shared::wake)
    }

    fn mute(&self, on: bool) {
        self.shared.iter().for_each(|shared| shared.mute(on));
    }

    fn report(&self, status: &mut Status, playing: bool) {
        status.usb_plugged = self.usb.is_some();
        status.usb_refused = playing && self.usb.is_some() && self.exclusive.is_none();
        status.usb_format = self.exclusive.as_ref().map_or_else(String::new, Exclusive::describe);
    }
}

/// Whether this system can give a USB DAC to one app.
pub fn exclusive_available() -> bool {
    #[cfg(target_os = "android")]
    return crate::usb_audio::available();
    #[cfg(not(target_os = "android"))]
    false
}

/// Read window size per audio / loudness reader (64 KiB).
const READ_WINDOW_BYTES: usize = 64 * 1024;

static STREAM_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn stream_cache_dir() -> PathBuf {
    crate::store::dir().join("stream-cache")
}

/// Remove orphaned temporary stream files left behind by a previous abnormal exit.
pub fn cleanup_stream_cache() {
    for dir in [stream_cache_dir(), std::env::temp_dir().join("enji-stream-cache")] {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("stream-") && name.ends_with(".tmp"))
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

struct TempStreamFile {
    path: PathBuf,
    keep: Arc<AtomicBool>,
}

impl Drop for TempStreamFile {
    fn drop(&mut self) {
        if !self.keep.load(Ordering::Acquire) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Clone)]
enum Backing {
    Temp(Arc<TempStreamFile>),
    Local(Arc<PathBuf>),
}

impl Backing {
    fn path(&self) -> &Path {
        match self {
            Backing::Temp(temp) => &temp.path,
            Backing::Local(path) => path.as_path(),
        }
    }
}

fn create_temp_stream_file() -> io::Result<(File, Backing)> {
    let pid = std::process::id();
    let seq = STREAM_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = format!("stream-{pid}-{seq}.tmp");
    let dirs = [stream_cache_dir(), std::env::temp_dir().join("enji-stream-cache")];
    let mut last_err = None;
    for dir in dirs {
        if let Err(err) = fs::create_dir_all(&dir) {
            last_err = Some(err);
            continue;
        }
        let path = dir.join(&name);
        match OpenOptions::new().create_new(true).write(true).read(true).open(&path) {
            Ok(file) => {
                return Ok((
                    file,
                    Backing::Temp(Arc::new(TempStreamFile { path, keep: Arc::new(AtomicBool::new(false)) })),
                ));
            }
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("unable to create stream cache file")))
}

/// Small windowed reader over an independent OS file handle.
/// Never caches stale EOF across concurrent appends and caps per-reader memory at 64 KiB.
struct FileWindow {
    file: File,
    buf: Vec<u8>,
    buf_start: u64,
    buf_len: usize,
    file_pos: u64,
}

impl FileWindow {
    fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        Ok(Self {
            file,
            buf: Vec::new(),
            buf_start: 0,
            buf_len: 0,
            file_pos: 0,
        })
    }

    fn read_at(&mut self, offset: u64, out: &mut [u8], max_end: u64) -> io::Result<usize> {
        if out.is_empty() || offset >= max_end {
            return Ok(0);
        }
        let buf_end = self.buf_start.saturating_add(self.buf_len as u64);
        if offset >= self.buf_start && offset < buf_end {
            let from = (offset - self.buf_start) as usize;
            let avail = ((buf_end.min(max_end)) - offset) as usize;
            let n = out.len().min(avail);
            out[..n].copy_from_slice(&self.buf[from..from + n]);
            return Ok(n);
        }
        if self.buf.is_empty() {
            self.buf.resize(READ_WINDOW_BYTES, 0);
        }
        if self.file_pos != offset {
            self.file.seek(SeekFrom::Start(offset))?;
            self.file_pos = offset;
        }
        let want = ((max_end - offset).min(self.buf.len() as u64)) as usize;
        let n = loop {
            match self.file.read(&mut self.buf[..want]) {
                Ok(n) => break n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        };
        self.buf_start = offset;
        self.buf_len = n;
        self.file_pos = self.file_pos.saturating_add(n as u64);
        let copied = out.len().min(n);
        out[..copied].copy_from_slice(&self.buf[..copied]);
        Ok(copied)
    }

    fn read_exact_at(&mut self, mut offset: u64, mut out: &mut [u8], max_end: u64) -> io::Result<()> {
        while !out.is_empty() {
            let n = self.read_at(offset, out, max_end)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            offset = offset.saturating_add(n as u64);
            out = &mut out[n..];
        }
        Ok(())
    }
}

/// A song backed by a local file or a temporary stream-cache file on disk.
#[derive(Clone)]
pub struct Stream {
    inner: Arc<(Mutex<Buffer>, Condvar)>,
}

#[derive(Default, PartialEq)]
enum Receipt {
    #[default]
    Receiving,
    Complete,
    Failed,
}

#[derive(Default)]
struct Buffer {
    // Field order matters: `writer` drops before `backing` so the OS write handle
    // closes before `TempStreamFile::drop` unlinks the temp file on Windows.
    writer: Option<File>,
    backing: Option<Backing>,
    written: u64,
    total: Option<u64>,
    receipt: Receipt,
    /// Another song started: playback readers stop, even for a complete file.
    cancelled: bool,
}

impl Stream {
    /// Create a disk-backed streaming buffer in `stream-cache/` for online audio
    /// or non-native document providers.
    pub fn new(total: Option<u64>) -> Self {
        let buffer = match create_temp_stream_file() {
            Ok((writer, backing)) => Buffer {
                writer: Some(writer),
                backing: Some(backing),
                written: 0,
                total,
                receipt: Receipt::Receiving,
                cancelled: false,
            },
            Err(_) => Buffer {
                writer: None,
                backing: None,
                written: 0,
                total,
                receipt: Receipt::Failed,
                cancelled: false,
            },
        };
        Self { inner: Arc::new((Mutex::new(buffer), Condvar::new())) }
    }

    /// Wrap an existing local audio file directly without copying its bytes into RAM.
    pub fn from_local(path: PathBuf, len: u64) -> Self {
        let buffer = Buffer {
            writer: None,
            backing: Some(Backing::Local(Arc::new(path))),
            written: len,
            total: Some(len),
            receipt: if len > 0 { Receipt::Complete } else { Receipt::Failed },
            cancelled: false,
        };
        Self { inner: Arc::new((Mutex::new(buffer), Condvar::new())) }
    }

    /// Create a streaming buffer that writes to `path` for an online song on
    /// its way into the persistent song cache. The file is deleted once every
    /// `Stream`, `Reader` and `CompleteReader` drops unless `keep` is set to
    /// `true` after the sidecar is committed.
    pub(crate) fn new_at(path: PathBuf, total: Option<u64>, keep: Arc<AtomicBool>) -> io::Result<Self> {
        let writer = OpenOptions::new().create_new(true).write(true).read(true).open(&path)?;
        let buffer = Buffer {
            writer: Some(writer),
            backing: Some(Backing::Temp(Arc::new(TempStreamFile { path, keep }))),
            written: 0,
            total,
            receipt: Receipt::Receiving,
            cancelled: false,
        };
        Ok(Self { inner: Arc::new((Mutex::new(buffer), Condvar::new())) })
    }

    fn change(&self, change: impl FnOnce(&mut Buffer)) {
        change(&mut self.inner.0.lock().unwrap_or_else(|e| e.into_inner()));
        self.inner.1.notify_all();
    }

    pub fn push(&self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        self.change(|b| {
            if b.receipt != Receipt::Receiving {
                return;
            }
            let Some(writer) = b.writer.as_mut() else {
                b.receipt = Receipt::Failed;
                return;
            };
            match writer.write_all(chunk) {
                Ok(()) => b.written = b.written.saturating_add(chunk.len() as u64),
                Err(_) => {
                    b.writer = None;
                    b.receipt = Receipt::Failed;
                }
            }
        });
    }

    /// The producer reached a successful EOF (not a read error or a cancelled
    /// request). Known byte lengths must agree before analysis may use the data.
    pub fn finish(&self) {
        self.change(|b| {
            if b.receipt == Receipt::Receiving {
                if let Some(mut writer) = b.writer.take() {
                    let _ = writer.flush();
                }
                let len = b.written;
                b.receipt = if len > 0 && b.total.is_none_or(|n| n == len) {
                    Receipt::Complete
                } else {
                    Receipt::Failed
                };
                b.total.get_or_insert(len);
            }
        });
    }

    /// Wake playback readers, but never publish a partial file for analysis.
    pub fn fail(&self) {
        self.change(|b| {
            if b.receipt == Receipt::Receiving {
                b.writer = None;
                b.receipt = Receipt::Failed;
            }
        });
    }

    pub fn cancel(&self) {
        self.change(|b| {
            b.cancelled = true;
            if b.receipt == Receipt::Receiving {
                b.writer = None;
                b.receipt = Receipt::Failed;
            }
        });
    }

    /// Open an independent read-only handle over a successfully completed stream.
    /// Switching songs after EOF does not revoke a complete file; the analysis job
    /// has its own cancellation token and keeps the backing file alive until dropped.
    pub(crate) fn open_complete(&self) -> Option<CompleteReader> {
        let (backing, len) = {
            let b = self.inner.0.lock().unwrap_or_else(|e| e.into_inner());
            if b.receipt != Receipt::Complete || b.written == 0 {
                return None;
            }
            (b.backing.clone()?, b.written)
        };
        let window = FileWindow::open(backing.path()).ok()?;
        Some(CompleteReader { window, backing, len, at: 0 })
    }

    pub fn cancelled(&self) -> bool {
        self.inner.0.lock().unwrap_or_else(|e| e.into_inner()).cancelled
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.inner.0.lock().unwrap_or_else(|e| e.into_inner()).receipt == Receipt::Complete
    }

    fn reader(&self) -> Reader {
        Reader { window: None, stream: self.clone(), at: 0 }
    }

    fn total(&self) -> Option<u64> {
        self.inner.0.lock().unwrap_or_else(|e| e.into_inner()).total
    }

    #[cfg(test)]
    pub(crate) fn backing_path(&self) -> Option<PathBuf> {
        self.inner
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .backing
            .as_ref()
            .map(|b| b.path().to_path_buf())
    }
}

/// Independent complete-file reader for loudness measurement and hashing.
/// Keeps the temporary cache file alive while in use and closes its OS file
/// handle before releasing the backing `Arc`.
pub(crate) struct CompleteReader {
    window: FileWindow,
    backing: Backing,
    len: u64,
    at: u64,
}

impl CompleteReader {
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    pub(crate) fn reopen(&self) -> Option<Self> {
        let window = FileWindow::open(self.backing.path()).ok()?;
        Some(Self {
            window,
            backing: self.backing.clone(),
            len: self.len,
            at: 0,
        })
    }

    pub(crate) fn read_exact_at(&mut self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        self.window.read_exact_at(offset, out, self.len)
    }
}

impl Read for CompleteReader {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let n = self.window.read_at(self.at, into, self.len)?;
        self.at = self.at.saturating_add(n as u64);
        Ok(n)
    }
}

impl Seek for CompleteReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl MediaSource for CompleteReader {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

struct Reader {
    // Field order matters: `window` drops before `stream` so the read handle
    // closes before `TempStreamFile::drop` unlinks the file.
    window: Option<FileWindow>,
    stream: Stream,
    at: u64,
}

impl Read for Reader {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        let (lock, arrived) = &*self.stream.inner;
        let (have, path_to_open) = {
            let mut buffer = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if buffer.cancelled {
                    return Ok(0);
                }
                let have = buffer.written;
                if self.at < have {
                    let path = if self.window.is_none() {
                        Some(
                            buffer
                                .backing
                                .as_ref()
                                .ok_or(io::ErrorKind::UnexpectedEof)?
                                .path()
                                .to_path_buf(),
                        )
                    } else {
                        None
                    };
                    break (have, path);
                }
                match buffer.receipt {
                    Receipt::Complete => return Ok(0),
                    Receipt::Failed => return Err(io::ErrorKind::UnexpectedEof.into()),
                    Receipt::Receiving => {}
                }
                buffer = arrived
                    .wait_timeout(buffer, Duration::from_millis(200))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        if let Some(path) = path_to_open {
            self.window = Some(FileWindow::open(&path)?);
        }
        let window = self.window.as_mut().expect("opened above");
        let n = window.read_at(self.at, into, have)?;
        self.at = self.at.saturating_add(n as u64);
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (lock, arrived) = &*self.stream.inner;
        let mut buffer = lock.lock().unwrap_or_else(|e| e.into_inner());
        let end = loop {
            if buffer.cancelled {
                break buffer.total.unwrap_or(buffer.written);
            }
            if let Some(total) = buffer.total {
                break total;
            }
            if buffer.receipt != Receipt::Receiving {
                break buffer.written;
            }
            if !matches!(to, SeekFrom::End(_)) {
                break 0;
            }
            buffer = arrived
                .wait_timeout(buffer, Duration::from_millis(200))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        };
        self.at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => end.checked_add_signed(by),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl MediaSource for Reader {
    fn is_seekable(&self) -> bool {
        true
    }

    /// The length, which symphonia's MP4 reader needs: without it, it
    /// never finds the end of an AAC song.
    fn byte_len(&self) -> Option<u64> {
        self.stream.total()
    }
}

/// Open the same track/codec, with the same gapless options, for playback
/// and for a separate strict full-file pass. Opening this does not meter PCM.
struct TrackDecoder {
    format: Box<dyn FormatReader>,
    codec: Box<dyn Codec>,
    track: u32,
    params: CodecParameters,
}

impl TrackDecoder {
    fn open(source: Box<dyn MediaSource>, verify: bool) -> Result<Self, String> {
        let probed = symphonia::default::get_probe()
            .format(
                &Hint::new(),
                MediaSourceStream::new(source, Default::default()),
                &FormatOptions { enable_gapless: true, ..Default::default() },
                &MetadataOptions::default(),
            )
            .map_err(|e| e.to_string())?;
        let format = probed.format;
        let track = format.tracks().iter()
            .find(|track| track.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
            .ok_or("没有音轨")?;
        let (track, params) = (track.id, track.codec_params.clone());
        let codec = symphonia::default::get_codecs().make(&params, &DecoderOptions { verify }).map_err(|e| e.to_string())?;
        Ok(Self { format, codec, track, params })
    }
}

/// A song's samples as symphonia decodes them, for the output. A packet
/// that does not decode is skipped; past a few in a row the song ends.
struct Decoded {
    input: TrackDecoder,
    channels: u16,
    rate: u32,
    total: Option<Duration>,
    samples: Vec<f32>,
    at: usize,
    /// Samples to drop after a seek, to land where it was asked.
    skip: usize,
}

impl Decoded {
    fn open(stream: &Stream) -> Result<Self, String> {
        let input = TrackDecoder::open(Box::new(stream.reader()), false)?;
        let rate = input.params.sample_rate.unwrap_or(44_100);
        let total = input.params.n_frames.map(|frames| Duration::from_secs_f64(frames as f64 / f64::from(rate)));
        let channels = input.params.channels.map_or(2, |channels| channels.count() as u16);
        let mut decoded = Self {
            input,
            channels,
            rate,
            total,
            samples: Vec::new(),
            at: 0,
            skip: 0,
        };
        // The first packet tells the real layout, which a stream may not
        // have said in its header.
        decoded.refill();
        Ok(decoded)
    }

    /// The next packet of the track decoded; false at the end.
    fn refill(&mut self) -> bool {
        let mut failures = 0;
        loop {
            let packet = match self.input.format.next_packet() {
                Ok(packet) => packet,
                Err(_) => return false,
            };
            if packet.track_id() != self.input.track {
                continue;
            }
            // A RIFF data chunk may advertise bytes past physical EOF. In
            // Symphonia 0.5 this can yield the same empty packet indefinitely.
            if packet.buf().is_empty() { return false; }
            match self.input.codec.decode(&packet) {
                Ok(audio) => {
                    let spec = *audio.spec();
                    let mut buffer = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
                    buffer.copy_interleaved_ref(audio);
                    self.channels = spec.channels.count() as u16;
                    self.rate = spec.rate;
                    self.samples = buffer.samples().to_vec();
                    self.at = self.skip.min(self.samples.len());
                    self.skip -= self.at;
                    if self.at < self.samples.len() {
                        return true;
                    }
                }
                Err(symphonia::core::errors::Error::DecodeError(_)) if failures < 8 => failures += 1,
                Err(symphonia::core::errors::Error::ResetRequired) => self.input.codec.reset(),
                Err(_) => return false,
            }
        }
    }
}

impl Iterator for Decoded {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.at >= self.samples.len() && !self.refill() {
            return None;
        }
        let sample = self.samples[self.at];
        self.at += 1;
        Some(sample)
    }
}

impl Source for Decoded {
    /// One span to the end: a song keeps its rate and channels. rodio
    /// starts its resampler afresh at each span, so a span per packet put a
    /// click at every packet, tens a second, heard as a low buzz, and after
    /// the one-sample span between packets swapped left and right.
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.total
    }
    fn try_seek(&mut self, at: Duration) -> Result<(), rodio::source::SeekError> {
        let time = Time::new(at.as_secs(), f64::from(at.subsec_nanos()) / 1e9);
        let seeked = self.input.format
            .seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.input.track) })
            .map_err(|e| rodio::source::SeekError::Other(Box::new(e)))?;
        self.input.codec.reset();
        self.samples.clear();
        self.at = 0;
        self.skip = seeked.required_ts.saturating_sub(seeked.actual_ts) as usize * usize::from(self.channels);
        Ok(())
    }
}

enum Command {
    Play(u64, Stream, f32),
    Pause,
    Resume,
    Seek(f64),
    Volume(f32),
    Exclusive(bool),
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    RouteChanged,
    #[cfg(target_os = "ios")]
    AllowWebViewAudio,
    #[cfg(target_os = "ios")]
    RestorePlaybackSession,
    Stop,
    StopSync(mpsc::Sender<()>),
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    /// Seconds into the song.
    pub position: f64,
    pub playing: bool,
    /// The song of this token has played to its end.
    pub ended: Option<u64>,
    pub error: Option<String>,
    /// The track whose sink actually opened (including while paused).
    pub gain_token: Option<u64>,
    /// Track gain applied in the signal path, before the user's independent volume.
    pub effective_gain_db: f32,
    /// The active USB route negotiated bit-perfect mixing, not merely a requested DAC.
    pub bit_perfect_bypass: bool,
    /// A USB output is plugged in, as far as anything wanted one.
    pub usb_plugged: bool,
    /// It is plugged in, and the song plays without it.
    pub usb_refused: bool,
    /// How the USB DAC plays now that the song has it alone; empty otherwise.
    pub usb_format: String,
}

struct AudioInner {
    commands: Option<mpsc::Sender<Command>>,
    volume: f32,
    exclusive: bool,
}

pub struct Audio {
    inner: Mutex<AudioInner>,
    status: Arc<Mutex<Status>>,
}

impl Audio {
    /// Prepare audio playback state without opening an OS output stream or
    /// spawning audio/route-watcher threads on cold start. The audio thread
    /// and platform output stream are created lazily on first `play()` (or
    /// immediately on Android when USB DAC exclusive mode is already enabled
    /// so the settings UI can report DAC attachment status).
    pub fn start(volume: f32, exclusive: bool) -> Self {
        let audio = Self {
            inner: Mutex::new(AudioInner {
                commands: None,
                volume,
                exclusive,
            }),
            status: Arc::new(Mutex::new(Status::default())),
        };
        #[cfg(target_os = "android")]
        if exclusive {
            let mut inner = audio.inner.lock().unwrap_or_else(|e| e.into_inner());
            let _ = audio.ensure_started(&mut inner);
        }
        audio
    }

    fn ensure_started(&self, inner: &mut AudioInner) -> mpsc::Sender<Command> {
        if let Some(existing) = &inner.commands {
            return existing.clone();
        }
        let (commands, receive) = mpsc::channel();
        let shared = self.status.clone();
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let wake = commands.clone();
        let volume = inner.volume;
        let exclusive = inner.exclusive;
        let _ = std::thread::Builder::new()
            .name("enji-audio".into())
            .spawn(move || {
                run(
                    receive,
                    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
                    wake,
                    shared,
                    volume,
                    exclusive,
                )
            });
        inner.commands = Some(commands.clone());
        commands
    }

    fn current_sender(&self) -> Option<mpsc::Sender<Command>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).commands.clone()
    }

    /// Make one normalization decision for this play. Seeks and route changes
    /// keep it; a bit-perfect route bypasses it only while that route is used.
    pub fn play(&self, token: u64, stream: Stream, gain_db: f32) {
        let sender = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            self.ensure_started(&mut inner)
        };
        let _ = sender.send(Command::Play(token, stream, gain_db));
    }
    pub fn pause(&self) {
        if let Some(sender) = self.current_sender() {
            let _ = sender.send(Command::Pause);
        }
    }
    /// Temporarily switch the iOS `AVAudioSession` to mixable `.playback` after
    /// stopping `RemoteIO`, so an embedded `WKWebView` can output sound.
    #[cfg(target_os = "ios")]
    pub fn allow_webview_audio(&self) {
        if let Some(sender) = self.current_sender() {
            let _ = sender.send(Command::AllowWebViewAudio);
        } else {
            crate::ios_audio::allow_webview_audio();
        }
    }
    /// Restore the exclusive `.playback` `AVAudioSession` on iOS after closing
    /// an embedded `WKWebView`.
    #[cfg(target_os = "ios")]
    pub fn restore_playback_session(&self) {
        if let Some(sender) = self.current_sender() {
            let _ = sender.send(Command::RestorePlaybackSession);
        } else {
            crate::ios_audio::restore_playback_session();
        }
    }
    pub fn resume(&self) {
        if let Some(sender) = self.current_sender() {
            let _ = sender.send(Command::Resume);
        }
    }
    pub fn seek(&self, seconds: f64) {
        if let Some(sender) = self.current_sender() {
            let _ = sender.send(Command::Seek(seconds));
        }
    }
    pub fn volume(&self, volume: f32) {
        let sender = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.volume = volume;
            inner.commands.clone()
        };
        if let Some(sender) = sender {
            let _ = sender.send(Command::Volume(volume));
        }
    }
    pub fn stop(&self) {
        if let Some(sender) = self.current_sender() {
            let _ = sender.send(Command::Stop);
        }
    }
    /// Stop playback and wait until the audio thread has dropped the active
    /// decoder and closed any local file handle (required on Windows before deleting).
    pub fn stop_sync(&self) {
        let Some(sender) = self.current_sender() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        if sender.send(Command::StopSync(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
    /// Whether a USB DAC is to be used alone, the song playing moving at once.
    pub fn exclusive(&self, on: bool) {
        let sender = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.exclusive = on;
            #[cfg(target_os = "android")]
            if on && inner.commands.is_none() {
                let _ = self.ensure_started(&mut inner);
                return;
            }
            inner.commands.clone()
        };
        if let Some(sender) = sender {
            let _ = sender.send(Command::Exclusive(on));
        }
    }

    /// Seconds into the song, as often as words change.
    pub fn position(&self) -> f64 {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).position
    }

    /// A song plays now.
    pub fn playing(&self) -> bool {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).playing
    }

    /// What the thread last reported; an ended song is reported once.
    pub fn status(&self) -> Status {
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        let now = status.clone();
        status.ended = None;
        status.error = None;
        now
    }

    #[cfg(test)]
    pub(crate) fn stub() -> (Self, AudioProbe) {
        let (commands, receive) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        (
            Self {
                inner: Mutex::new(AudioInner {
                    commands: Some(commands),
                    volume: 1.0,
                    exclusive: false,
                }),
                status: status.clone(),
            },
            AudioProbe { receive, status },
        )
    }
}

#[cfg(test)]
pub(crate) struct AudioProbe {
    receive: mpsc::Receiver<Command>,
    status: Arc<Mutex<Status>>,
}

#[cfg(test)]
impl AudioProbe {
    pub(crate) fn set_status(&self, status: Status) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = status;
    }

    pub(crate) fn take_seeks(&self) -> Vec<f64> {
        let mut seeks = Vec::new();
        while let Ok(command) = self.receive.try_recv() {
            if let Command::Seek(seconds) = command {
                seeks.push(seconds);
            }
        }
        seeks
    }
}

fn routed_gain(requested: f32, bit_perfect: bool) -> f32 {
    if bit_perfect || !requested.is_finite() { 0.0 } else { requested.clamp(-120.0, 60.0) }
}

/// Transparent below -2.0 dBFS (1:1 pass-through), smoothly saturating transients
/// via a C2-continuous hyperbolic tangent knee to stay strictly below -0.5 dBFS.
fn soft_limit_sample(sample: f32) -> f32 {
    const KNEE: f32 = 0.794_328_23; // 10^(-2.0 / 20)
    const CEIL: f32 = 0.944_060_88; // 10^(-0.5 / 20)
    const SPAN: f32 = CEIL - KNEE;
    if !sample.is_finite() {
        return 0.0;
    }
    let abs = sample.abs();
    if abs <= KNEE {
        sample
    } else {
        sample.signum() * (KNEE + SPAN * ((abs - KNEE) / SPAN).tanh())
    }
}

/// Lightweight per-sample gain + peak protection wrapper used only for positive
/// normalization gains on non-bit-perfect routes.
struct PeakLimitedSource<S> {
    input: S,
    factor: f32,
}

impl<S> PeakLimitedSource<S> {
    fn new(input: S, factor: f32) -> Self {
        Self { input, factor }
    }
}

impl<S> Iterator for PeakLimitedSource<S>
where
    S: Source<Item = f32>,
{
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        self.input.next().map(|sample| soft_limit_sample(sample * self.factor))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.input.size_hint()
    }
}

impl<S> Source for PeakLimitedSource<S>
where
    S: Source<Item = f32>,
{
    #[inline]
    fn current_frame_len(&self) -> Option<usize> {
        self.input.current_frame_len()
    }

    #[inline]
    fn channels(&self) -> u16 {
        self.input.channels()
    }

    #[inline]
    fn sample_rate(&self) -> u32 {
        self.input.sample_rate()
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        self.input.total_duration()
    }

    #[inline]
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.input.try_seek(pos)
    }
}

enum StartError {
    Decode(String),
    Output(String),
}

impl StartError {
    fn into_message(self) -> String {
        match self {
            Self::Decode(message) | Self::Output(message) => message,
        }
    }
}

/// Playback position and pause state preserved while all audio outputs are
/// temporarily disconnected on desktop, so playback resumes cleanly once a
/// device returns.
#[derive(Clone, Copy, Debug)]
struct Suspended {
    at: Duration,
    paused: bool,
}

fn seek_sink(output: &Output, sink: &Sink, at: Duration) {
    struct SeekingGuard<'a>(&'a Output);
    impl Drop for SeekingGuard<'_> {
        fn drop(&mut self) {
            self.0.set_seeking(false);
        }
    }
    output.set_seeking(true);
    let _guard = SeekingGuard(output);
    let _ = sink.try_seek(at);
}

/// Wraps `rodio::queue::SourcesQueueOutput` for a single decoded track so
/// `DynamicMixer` / `UniformSourceIterator` always sees the track's true
/// channel count and sample rate from the very first pull, and
/// `current_frame_len()` stays `None` (preventing `rodio` 0.20's 512-sample
/// fallback from resetting the resampler every ~5.8 ms).
pub(crate) struct TrackQueue {
    queue: rodio::queue::SourcesQueueOutput<f32>,
    channels: u16,
    rate: u32,
}

impl TrackQueue {
    pub(crate) fn new(
        queue: rodio::queue::SourcesQueueOutput<f32>,
        channels: u16,
        rate: u32,
    ) -> Self {
        Self {
            queue,
            channels,
            rate,
        }
    }
}

impl Iterator for TrackQueue {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        self.queue.next()
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.queue.size_hint()
    }
}

impl Source for TrackQueue {
    #[inline]
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    #[inline]
    fn channels(&self) -> u16 {
        self.channels
    }

    #[inline]
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        self.queue.total_duration()
    }

    #[inline]
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.queue.try_seek(pos)
    }
}

/// What a playing source decodes with: the ordinary symphonia decoder, or
/// the AV3A decoder for 臻音全景声.
enum TrackSource {
    Symphonia(Box<Decoded>),
    Av3a(av3a::Av3a),
}

/// Open the source for `stream`. An MP4 carrying an AV3A track (online or a
/// downloaded file) goes to the AV3A decoder; everything else (including
/// ordinary MP4/M4A audio) stays with symphonia.
fn open_track(stream: &Stream) -> Result<TrackSource, String> {
    if let Some(track) = av3a::probe_track(stream) {
        return av3a::Av3a::open_with_track(stream, track).map(TrackSource::Av3a);
    }
    Decoded::open(stream).map(|decoded| TrackSource::Symphonia(Box::new(decoded)))
}

/// Target interleaved samples per decoded chunk (about 4096 stereo frames).
/// Rounded down to a whole frame for the track's channel count so no chunk
/// ever splits a multi-channel frame.
const PCM_CHUNK_TARGET_SAMPLES: usize = 8192;
/// Decoded chunks buffered ahead of playback: about 1.37 s at 96 kHz stereo
/// and 2.97 s at 44.1 kHz stereo, bounded so a long track never loads into RAM.
const PCM_QUEUE_CHUNKS: usize = 32;
/// Maximum reusable PCM buffers in flight: queue capacity + 1 active consumer
/// chunk + 1 in-flight producer chunk. Keeping `recycled` pre-allocated to this
/// bound avoids both allocations and frees on the real-time audio callback.
const PCM_RECYCLE_CAP: usize = PCM_QUEUE_CHUNKS + 2;

fn chunk_samples_for(channels: u16) -> usize {
    let channels = usize::from(channels.max(1));
    (PCM_CHUNK_TARGET_SAMPLES / channels).max(1) * channels
}

enum QueueItem {
    Chunk { generation: u64, samples: Vec<f32> },
    Eof { generation: u64 },
}

struct QueueState {
    ready: VecDeque<QueueItem>,
    recycled: Vec<Vec<f32>>,
    seek_generation: u64,
    seek_target: Duration,
    stopped: bool,
    exited: bool,
}

struct DecodeShared {
    state: Mutex<QueueState>,
    producer_cv: Condvar,
    exit_cv: Condvar,
    /// Whole silent frames injected during queue underruns or async seek
    /// refills for the current seek generation; subtracted from `Sink::get_pos`.
    underrun_frames: AtomicU64,
    rate: u32,
}

impl DecodeShared {
    fn stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.stopped = true;
        self.producer_cv.notify_all();
    }
}

/// Control handle held by the audio thread to adjust reported position for
/// underrun silence and to wait for the decoder thread to close file handles.
struct DecoderHandle {
    shared: Arc<DecodeShared>,
}

impl DecoderHandle {
    fn underrun_duration(&self) -> Duration {
        let frames = self.shared.underrun_frames.load(Ordering::Acquire);
        if frames == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(frames as f64 / f64::from(self.shared.rate.max(1)))
    }

    fn stop(&self) {
        self.shared.stop();
    }

    fn stop_and_wait(&self, timeout: Duration) {
        self.shared.stop();
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while !state.exited {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, wait_res) = self
                .shared
                .exit_cv
                .wait_timeout(state, remaining)
                .unwrap_or_else(|e| e.into_inner());
            state = next;
            if wait_res.timed_out() {
                break;
            }
        }
    }
}

/// Playback-paced loudness (and optional beat tap) derived from the samples
/// actually pulled by the output callback. Cheap enough for real-time use;
/// beat detection itself runs on its own thread.
struct PlaybackMeter {
    channels: u16,
    channel_at: u16,
    frame_sum: f32,
    low: f32,
    alpha: f32,
    energy: f32,
    bass: f32,
    frames: u32,
}

impl PlaybackMeter {
    fn new(channels: u16, rate: u32) -> Self {
        let channels = channels.max(1);
        let rate = rate.max(1);
        let alpha = 1.0 - (-2.0 * std::f32::consts::PI * 150.0 / rate as f32).exp();
        Self { channels, channel_at: 0, frame_sum: 0.0, low: 0.0, alpha, energy: 0.0, bass: 0.0, frames: 0 }
    }

    fn reset(&mut self) {
        self.channel_at = 0;
        self.frame_sum = 0.0;
        self.low = 0.0;
        self.energy = 0.0;
        self.bass = 0.0;
        self.frames = 0;
    }

    #[inline]
    fn push(&mut self, sample: f32, beat_generation: u64) {
        self.frame_sum += sample;
        self.channel_at += 1;
        if self.channel_at < self.channels {
            return;
        }
        let mono = self.frame_sum / f32::from(self.channels);
        self.frame_sum = 0.0;
        self.channel_at = 0;
        self.low += self.alpha * (mono - self.low);
        self.energy += mono * mono;
        self.bass += self.low * self.low;
        self.frames += 1;
        if self.frames >= 1024 {
            let frames = self.frames as f32;
            LEVEL.store((self.energy / frames).sqrt().to_bits(), Ordering::Relaxed);
            BASS.store((self.bass / frames).sqrt().to_bits(), Ordering::Relaxed);
            self.energy = 0.0;
            self.bass = 0.0;
            self.frames = 0;
        }
        if FOLLOW_BEAT.load(Ordering::Relaxed) {
            beat_tap_push(beat_generation, mono);
        }
    }
}

/// A non-blocking playback source over PCM decoded on its own thread. The
/// real-time output callback only copies already-decoded samples, so disk
/// I/O, network stream waits, codec work and beat detection never stall it.
struct BufferedSource {
    shared: Arc<DecodeShared>,
    current: Vec<f32>,
    at: usize,
    /// Remaining silent samples in the current underrun frame so a multi-channel
    /// stream never shifts phase when audio resumes.
    silent_remaining: u16,
    eof: bool,
    generation: u64,
    beat_generation: u64,
    meter: PlaybackMeter,
    channels: u16,
    rate: u32,
    total: Option<Duration>,
}

impl BufferedSource {
    fn spawn(mut source: TrackSource, prefetch: bool) -> (Self, DecoderHandle) {
        let channels = source.channels().max(1);
        let rate = source.sample_rate().max(1);
        let total = source.total_duration();
        let chunk_samples = chunk_samples_for(channels);
        PLAYBACK_RATE.store(rate, Ordering::Release);
        let beat_generation = BEAT_GENERATION.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        // Prefetch one frame-aligned chunk on the control thread when starting
        // from the beginning so the first callback already has samples; skipped
        // on route restoration when an immediate seek follows.
        let mut current = if prefetch {
            Vec::with_capacity(chunk_samples)
        } else {
            Vec::new()
        };
        let mut ended = false;
        if prefetch {
            while current.len() < chunk_samples {
                match source.next() {
                    Some(sample) => current.push(sample),
                    None => {
                        ended = true;
                        break;
                    }
                }
            }
            let ch = usize::from(channels);
            let aligned_len = (current.len() / ch) * ch;
            current.truncate(aligned_len);
        }
        let mut ready = VecDeque::with_capacity(PCM_QUEUE_CHUNKS + 1);
        if ended {
            ready.push_back(QueueItem::Eof { generation: 0 });
        }
        let shared = Arc::new(DecodeShared {
            state: Mutex::new(QueueState {
                ready,
                recycled: Vec::with_capacity(PCM_RECYCLE_CAP),
                seek_generation: 0,
                seek_target: Duration::ZERO,
                stopped: false,
                exited: false,
            }),
            producer_cv: Condvar::new(),
            exit_cv: Condvar::new(),
            underrun_frames: AtomicU64::new(0),
            rate,
        });
        let worker_shared = Arc::clone(&shared);
        if std::thread::Builder::new()
            .name("enji-decode".into())
            .spawn(move || produce_pcm(source, worker_shared, chunk_samples, 0, ended))
            .is_err()
        {
            let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            state.exited = true;
        }
        let handle = DecoderHandle {
            shared: Arc::clone(&shared),
        };
        let buffered = Self {
            shared,
            current,
            at: 0,
            silent_remaining: 0,
            eof: false,
            generation: 0,
            beat_generation,
            meter: PlaybackMeter::new(channels, rate),
            channels,
            rate,
            total,
        };
        (buffered, handle)
    }

    #[inline]
    fn emit_silent_frame(&mut self) -> f32 {
        self.shared.underrun_frames.fetch_add(1, Ordering::Relaxed);
        self.silent_remaining = self.channels.saturating_sub(1);
        self.meter.push(0.0, self.beat_generation);
        0.0
    }
}

impl Drop for BufferedSource {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

/// Decode thread entry: drops `source` (closing any OS file handle) BEFORE
/// setting `exited` and waking `stop_sync`, even if the loop unwinds.
fn produce_pcm(
    source: TrackSource,
    shared: Arc<DecodeShared>,
    chunk_samples: usize,
    generation: u64,
    eof: bool,
) {
    struct ExitGuard(Arc<DecodeShared>);
    impl Drop for ExitGuard {
        fn drop(&mut self) {
            let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
            state.exited = true;
            self.0.exit_cv.notify_all();
        }
    }
    let _guard = ExitGuard(Arc::clone(&shared));
    run_decode_loop(source, &shared, chunk_samples, generation, eof);
}

/// Decode loop: fills the bounded queue at its own pace, applies seeks even
/// after reaching EOF or while paused, and exits only when stopped.
fn run_decode_loop(
    mut source: TrackSource,
    shared: &DecodeShared,
    chunk_samples: usize,
    mut generation: u64,
    mut eof: bool,
) {
    let channels = usize::from(source.channels().max(1));
    loop {
        let (pending_seek, mut samples) = {
            let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if state.stopped {
                    return;
                }
                if state.seek_generation != generation {
                    break (Some((state.seek_generation, state.seek_target)), Vec::new());
                }
                if eof || state.ready.len() >= PCM_QUEUE_CHUNKS {
                    state = shared.producer_cv.wait(state).unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let buf = state
                    .recycled
                    .pop()
                    .unwrap_or_else(|| Vec::with_capacity(chunk_samples));
                break (None, buf);
            }
        };

        if let Some((target_gen, target)) = pending_seek {
            generation = target_gen;
            // Ignore transient seek errors rather than terminating the decoder
            // thread: the next `source.next()` either continues or emits EOF
            // for `generation`, and any subsequent seek still recovers cleanly.
            let _ = source.try_seek(target);
            eof = false;
            continue;
        }

        samples.clear();
        while samples.len() < chunk_samples {
            match source.next() {
                Some(sample) => samples.push(sample),
                None => break,
            }
        }
        let aligned_len = (samples.len() / channels) * channels;
        samples.truncate(aligned_len);

        let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.stopped {
            return;
        }
        if state.seek_generation != generation {
            samples.clear();
            if state.recycled.len() < PCM_RECYCLE_CAP {
                state.recycled.push(samples);
            }
            continue;
        }
        if samples.is_empty() {
            eof = true;
            state.ready.push_back(QueueItem::Eof { generation });
        } else {
            state.ready.push_back(QueueItem::Chunk { generation, samples });
        }
    }
}

impl Iterator for BufferedSource {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        loop {
            if self.at < self.current.len() {
                let sample = self.current[self.at];
                self.at += 1;
                self.meter.push(sample, self.beat_generation);
                return Some(sample);
            }
            if self.silent_remaining > 0 {
                self.silent_remaining -= 1;
                self.meter.push(0.0, self.beat_generation);
                return Some(0.0);
            }
            if self.eof {
                return None;
            }
            match self.shared.state.try_lock() {
                Ok(mut state) => {
                    let mut freed = false;
                    if self.current.capacity() > 0 {
                        let mut old = std::mem::take(&mut self.current);
                        old.clear();
                        if state.recycled.len() < PCM_RECYCLE_CAP {
                            state.recycled.push(old);
                        }
                        self.at = 0;
                        freed = true;
                    }
                    let mut found_chunk = None;
                    let mut hit_eof = false;
                    while let Some(item) = state.ready.pop_front() {
                        freed = true;
                        match item {
                            QueueItem::Chunk { generation, mut samples } => {
                                if generation == self.generation {
                                    found_chunk = Some(samples);
                                    break;
                                }
                                samples.clear();
                                if state.recycled.len() < PCM_RECYCLE_CAP {
                                    state.recycled.push(samples);
                                }
                            }
                            QueueItem::Eof { generation } => {
                                if generation == self.generation {
                                    hit_eof = true;
                                    break;
                                }
                            }
                        }
                    }
                    let exited = state.exited;
                    drop(state);
                    if freed {
                        self.shared.producer_cv.notify_one();
                    }
                    if let Some(samples) = found_chunk {
                        self.current = samples;
                        self.at = 0;
                        continue;
                    }
                    if hit_eof || exited {
                        self.eof = true;
                        return None;
                    }
                    // The decoder is briefly behind (for example while a network
                    // stream or a seek is refilling): emit a whole silent frame
                    // instead of blocking the real-time callback.
                    return Some(self.emit_silent_frame());
                }
                Err(TryLockError::WouldBlock) => {
                    return Some(self.emit_silent_frame());
                }
                Err(TryLockError::Poisoned(poisoned)) => {
                    let mut state = poisoned.into_inner();
                    state.stopped = true;
                    self.eof = true;
                    return None;
                }
            }
        }
    }
}

impl Source for BufferedSource {
    #[inline]
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    #[inline]
    fn channels(&self) -> u16 {
        self.channels
    }

    #[inline]
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        self.total
    }

    #[inline]
    fn try_seek(&mut self, at: Duration) -> Result<(), rodio::source::SeekError> {
        self.generation = self.generation.wrapping_add(1);
        self.beat_generation = BEAT_GENERATION.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.at = 0;
        self.silent_remaining = 0;
        self.eof = false;
        self.meter.reset();
        self.shared.underrun_frames.store(0, Ordering::Release);
        {
            let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if self.current.capacity() > 0 {
                let mut old = std::mem::take(&mut self.current);
                old.clear();
                if state.recycled.len() < PCM_RECYCLE_CAP {
                    state.recycled.push(old);
                }
            }
            while let Some(item) = state.ready.pop_front() {
                if let QueueItem::Chunk { mut samples, .. } = item {
                    samples.clear();
                    if state.recycled.len() < PCM_RECYCLE_CAP {
                        state.recycled.push(samples);
                    }
                }
            }
            state.seek_generation = self.generation;
            state.seek_target = at;
        }
        self.shared.producer_cv.notify_one();
        Ok(())
    }
}

impl Iterator for TrackSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        match self {
            Self::Symphonia(source) => source.next(),
            Self::Av3a(source) => source.next(),
        }
    }
}

impl Source for TrackSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        match self {
            Self::Symphonia(source) => source.channels(),
            Self::Av3a(source) => source.channels(),
        }
    }

    fn sample_rate(&self) -> u32 {
        match self {
            Self::Symphonia(source) => source.sample_rate(),
            Self::Av3a(source) => source.sample_rate(),
        }
    }

    fn total_duration(&self) -> Option<Duration> {
        match self {
            Self::Symphonia(source) => source.total_duration(),
            Self::Av3a(source) => source.total_duration(),
        }
    }

    fn try_seek(&mut self, at: Duration) -> Result<(), rodio::source::SeekError> {
        match self {
            Self::Symphonia(source) => source.try_seek(at),
            Self::Av3a(source) => source.try_seek(at),
        }
    }
}

fn append_track<S>(sink: &Sink, source: S, volume: f32, gain_db: f32, start_paused: bool)
where
    S: Source<Item = f32> + Send + 'static,
{
    sink.set_volume(volume);
    if start_paused {
        sink.pause();
    }
    if gain_db == 0.0 {
        sink.append(source);
    } else if gain_db > 0.0 {
        sink.append(PeakLimitedSource::new(source, 10.0f32.powf(gain_db / 20.0)));
    } else {
        sink.append(source.amplify(10.0f32.powf(gain_db / 20.0)));
    }
}

fn playback_position(sink: &Sink, decoder: Option<&DecoderHandle>) -> Duration {
    let raw = sink.get_pos();
    match decoder {
        Some(handle) => raw.saturating_sub(handle.underrun_duration()),
        None => raw,
    }
}

/// `stream` playing on `output` from its start. Choose the gain only after
/// the output route is known: a requested USB route may really have fallen back.
/// Configure and append the source before registering the queue with the mixer
/// so the mixer never observes an empty 1ch/48 kHz placeholder queue.
fn start_with_pause(
    output: &mut Output,
    stream: &Stream,
    volume: f32,
    gain_db: f32,
    start_paused: bool,
    prefetch: bool,
) -> Result<(Sink, DecoderHandle), StartError> {
    let source = open_track(stream)
        .map_err(|e| StartError::Decode(format!("无法解码这首歌：{e}")))?;
    let (source, handle) = BufferedSource::spawn(source, prefetch);
    let channels = source.channels();
    let rate = source.sample_rate();
    let sink = output
        .attach_track(channels, rate, |sink, bit_perfect| {
            let effective_gain = routed_gain(gain_db, bit_perfect);
            append_track(sink, source, volume, effective_gain, start_paused);
        })
        .map_err(StartError::Output)?;
    Ok((sink, handle))
}

/// Starts `stream` at `at` on what `output` gives now, preserving `paused`.
fn restore_on(
    output: &mut Output,
    stream: &Stream,
    volume: f32,
    gain_db: f32,
    at: Duration,
    paused: bool,
) -> Result<(Sink, DecoderHandle), StartError> {
    let need_seek = !at.is_zero();
    let (sink, handle) = start_with_pause(output, stream, volume, gain_db, true, !need_seek)?;
    let mute_during_seek = paused || need_seek;
    if mute_during_seek {
        output.mute(true);
    }
    if output.wake() {
        if need_seek && !output.is_broken() {
            seek_sink(output, &sink, at);
        }
        if paused {
            output.rest();
        } else {
            sink.play();
        }
    }
    if mute_during_seek {
        output.mute(false);
    }
    Ok((sink, handle))
}

fn run(
    commands: mpsc::Receiver<Command>,
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    wake: mpsc::Sender<Command>,
    status: Arc<Mutex<Status>>,
    mut volume: f32,
    exclusive: bool,
) {
    let report = |f: &dyn Fn(&mut Status)| f(&mut status.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    let mut output = Output::open_desktop(wake);
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let mut output = match Output::open() {
        Ok(found) => found,
        Err(e) => {
            let message = format!("没有可用的音频输出：{e}");
            report(&|s| s.error = Some(message.clone()));
            return;
        }
    };
    let _ = output.set_exclusive(exclusive);
    let mut sink: Option<Sink> = None;
    let mut decoder: Option<DecoderHandle> = None;
    let mut current: Option<u64> = None;
    // What plays, to start it again on another output.
    let mut song: Option<Stream> = None;
    let mut suspended: Option<Suspended> = None;
    let mut missing_since: Option<Instant> = None;
    let mut no_output_reported = false;
    let mut gain_db = 0.0;
    let mut looked = Instant::now();
    loop {
        let mut moving = false;
        match commands.recv_timeout(Duration::from_millis(30)) {
            Ok(Command::Play(token, stream, requested)) => {
                sink = None;
                if let Some(old) = decoder.take() {
                    old.stop();
                }
                current = None;
                song = None;
                suspended = None;
                gain_db = requested;
                output.refresh_before_play();
                match start_with_pause(&mut output, &stream, volume, gain_db, false, true) {
                    Ok((next, handle)) => {
                        let woke = output.wake();
                        sink = Some(next);
                        decoder = Some(handle);
                        current = Some(token);
                        song = Some(stream);
                        output.mark_missing(false);
                        missing_since = None;
                        no_output_reported = false;
                        if !woke || output.is_broken() {
                            moving = output.moved();
                        }
                    }
                    Err(StartError::Output(message)) if output.can_suspend_on_output_error() => {
                        output.release();
                        output.mark_missing(true);
                        current = Some(token);
                        song = Some(stream);
                        suspended = Some(Suspended {
                            at: Duration::ZERO,
                            paused: false,
                        });
                        missing_since.get_or_insert_with(Instant::now);
                        if !no_output_reported {
                            no_output_reported = true;
                            report(&|s| {
                                s.error = Some(format!(
                                    "没有可用的音频输出，接入设备后将自动恢复：{message}"
                                ));
                            });
                        }
                    }
                    Err(err) => {
                        output.rest();
                        let message = err.into_message();
                        report(&|s| s.error = Some(message.clone()));
                    }
                }
            }
            Ok(Command::Pause) => {
                if let Some(active) = &sink {
                    active.pause();
                    output.rest();
                } else if let Some(saved) = &mut suspended {
                    saved.paused = true;
                }
            }
            #[cfg(target_os = "ios")]
            Ok(Command::AllowWebViewAudio) => {
                if let Some(active) = &sink {
                    active.pause();
                } else if let Some(saved) = &mut suspended {
                    saved.paused = true;
                }
                output.rest();
                crate::ios_audio::allow_webview_audio();
            }
            #[cfg(target_os = "ios")]
            Ok(Command::RestorePlaybackSession) => {
                crate::ios_audio::restore_playback_session();
            }
            Ok(Command::Resume) => {
                if let Some(active) = &sink {
                    let woke = output.wake();
                    active.play();
                    if !woke || output.is_broken() {
                        moving = output.moved();
                    }
                } else if let Some(saved) = &mut suspended {
                    saved.paused = false;
                    moving = output.moved();
                }
            }
            Ok(Command::Seek(seconds)) => {
                let target = Duration::from_secs_f64(seconds.max(0.0));
                if let Some(active) = sink.take() {
                    if output.is_broken() {
                        let paused = active.is_paused();
                        drop(active);
                        if let Some(old) = decoder.take() {
                            old.stop();
                        }
                        output.release();
                        suspended = Some(Suspended { at: target, paused });
                        moving = true;
                    } else {
                        // A seek waits for the output to read on.
                        let paused = active.is_paused();
                        if paused {
                            output.mute(true);
                        }
                        let woke = output.wake();
                        if woke {
                            seek_sink(&output, &active, target);
                            if paused {
                                output.rest();
                            }
                        }
                        if paused {
                            output.mute(false);
                        }
                        sink = Some(active);
                        if !woke || output.is_broken() {
                            moving = output.moved();
                        }
                    }
                } else if let Some(saved) = &mut suspended {
                    saved.at = target;
                }
            }
            Ok(Command::Volume(level)) => {
                volume = level;
                sink.iter().for_each(|sink| sink.set_volume(level));
            }
            Ok(Command::Exclusive(on)) => {
                moving = output.set_exclusive(on);
            }
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            Ok(Command::RouteChanged) => {
                moving = output.moved();
            }
            Ok(Command::Stop) => {
                if sink.take().is_some() {
                    output.rest();
                }
                if let Some(old) = decoder.take() {
                    old.stop();
                }
                if output.is_broken() {
                    output.release();
                }
                output.mark_missing(false);
                current = None;
                song = None;
                suspended = None;
                missing_since = None;
                no_output_reported = false;
            }
            Ok(Command::StopSync(done)) => {
                if sink.take().is_some() {
                    output.rest();
                }
                if let Some(stream) = song.take() {
                    stream.cancel();
                }
                if let Some(old) = decoder.take() {
                    old.stop_and_wait(Duration::from_secs(1));
                }
                if output.is_broken() {
                    output.release();
                }
                output.mark_missing(false);
                current = None;
                suspended = None;
                missing_since = None;
                no_output_reported = false;
                let _ = done.send(());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if looked.elapsed() >= LOOK_AGAIN {
            looked = Instant::now();
            moving |= output.moved();
            if !moving
                && suspended.is_some()
                && !no_output_reported
                && missing_since.is_some_and(|since| since.elapsed() >= LOOK_AGAIN)
            {
                no_output_reported = true;
                report(&|s| {
                    s.error = Some("没有可用的音频输出，接入设备后将自动恢复".to_string());
                });
            }
        }
        if moving {
            if current.is_some()
                && let Some(stream) = &song
            {
                let target = if let Some(old) = sink.take() {
                    let state = Suspended {
                        at: playback_position(&old, decoder.as_ref()),
                        paused: old.is_paused(),
                    };
                    drop(old);
                    if let Some(old_decoder) = decoder.take() {
                        old_decoder.stop();
                    }
                    Some(state)
                } else {
                    suspended
                };
                if let Some(target) = target {
                    output.release();
                    match restore_on(&mut output, stream, volume, gain_db, target.at, target.paused) {
                        Ok((next, handle)) => {
                            sink = Some(next);
                            decoder = Some(handle);
                            suspended = None;
                            output.mark_missing(false);
                            missing_since = None;
                            no_output_reported = false;
                        }
                        Err(StartError::Output(message)) if output.can_suspend_on_output_error() => {
                            output.release();
                            output.mark_missing(true);
                            suspended = Some(target);
                            let since = *missing_since.get_or_insert_with(Instant::now);
                            if !no_output_reported && since.elapsed() >= LOOK_AGAIN {
                                no_output_reported = true;
                                eprintln!(
                                    "enji-audio: output unavailable, waiting for device: {message}"
                                );
                                report(&|s| {
                                    s.error = Some(format!(
                                        "没有可用的音频输出，接入设备后将自动恢复：{message}"
                                    ));
                                });
                            }
                        }
                        Err(err) => {
                            current = None;
                            song = None;
                            suspended = None;
                            missing_since = None;
                            let message = err.into_message();
                            report(&|s| s.error = Some(message.clone()));
                        }
                    }
                }
            } else {
                // No active song: release the stale output stream so the old
                // device is freed immediately and the next play opens the new
                // default output.
                output.release();
                output.mark_missing(false);
                missing_since = None;
                no_output_reported = false;
            }
        }
        let mut ended = false;
        {
            let mut now = status.lock().unwrap_or_else(|e| e.into_inner());
            output.report(&mut now, current.is_some());
            match &sink {
                Some(sink) => {
                    now.position = playback_position(sink, decoder.as_ref()).as_secs_f64();
                    now.playing = !sink.is_paused() && !sink.empty();
                    if sink.empty()
                        && !output.is_broken()
                        && let Some(token) = current.take()
                    {
                        now.ended = Some(token);
                        song = None;
                        suspended = None;
                        ended = true;
                    }
                }
                None => {
                    now.position = suspended.map_or(0.0, |saved| saved.at.as_secs_f64());
                    now.playing = false;
                }
            }
            now.gain_token = current;
            now.bit_perfect_bypass = current.is_some() && output.bit_perfect();
            now.effective_gain_db = if current.is_some() { routed_gain(gain_db, now.bit_perfect_bypass) } else { 0.0 };
        }
        if ended {
            if let Some(old) = decoder.take() {
                old.stop();
            }
            output.rest();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoded, Stream};
    use rodio::source::UniformSourceIterator;

    /// Two seconds of a 440 Hz tone at 44.1 kHz as a WAV, the right channel
    /// half as loud as the left.
    fn tone() -> Vec<u8> {
        let frames = 88_200u32;
        let mut wav = Vec::new();
        let mut put = |bytes: &[u8]| wav.extend_from_slice(bytes);
        put(b"RIFF");
        put(&(36 + frames * 4).to_le_bytes());
        put(b"WAVEfmt ");
        put(&16u32.to_le_bytes());
        put(&1u16.to_le_bytes());
        put(&2u16.to_le_bytes());
        put(&44_100u32.to_le_bytes());
        put(&(44_100u32 * 4).to_le_bytes());
        put(&4u16.to_le_bytes());
        put(&16u16.to_le_bytes());
        put(b"data");
        put(&(frames * 4).to_le_bytes());
        for i in 0..frames {
            let left = (i as f32 / 44_100.0 * 440.0 * std::f32::consts::TAU).sin() * 16_000.0;
            put(&(left as i16).to_le_bytes());
            put(&((left / 2.0) as i16).to_le_bytes());
        }
        wav
    }

    #[test]
    fn only_a_successful_complete_receipt_survives_playback_cancellation() {
        use std::io::Read;
        let stream = Stream::new(None);
        let temp_path = stream.backing_path().unwrap();
        assert!(temp_path.exists());
        assert_eq!(stream.reader().read(&mut []).unwrap(), 0);
        stream.push(b"abcd");
        assert!(stream.open_complete().is_none());
        stream.finish();
        let mut sealed = stream.open_complete().unwrap();
        assert_eq!(stream.total(), Some(4));
        stream.cancel();
        stream.fail();
        stream.push(b"late");
        assert_eq!(stream.reader().read(&mut [0; 1]).unwrap(), 0);
        let mut got = Vec::new();
        sealed.read_to_end(&mut got).unwrap();
        assert_eq!(got.as_slice(), b"abcd");
        // Dropping `stream` while `sealed` still holds the backing keeps the file alive.
        drop(stream);
        assert!(temp_path.exists());
        drop(sealed);
        // Once every reader and stream reference drops, the temporary cache file is deleted.
        assert!(!temp_path.exists());

        for length in [Some(2), Some(6)] {
            let wrong = Stream::new(length);
            wrong.push(b"abcd");
            wrong.finish();
            assert!(wrong.open_complete().is_none());
            assert_eq!(wrong.reader().read_to_end(&mut Vec::new()).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
        }
        for end in [Stream::fail, Stream::cancel] {
            let partial = Stream::new(None);
            partial.push(b"prefix");
            end(&partial);
            partial.finish();
            assert!(partial.open_complete().is_none());
        }
        let empty = Stream::new(None);
        empty.finish();
        assert!(empty.open_complete().is_none());
    }

    #[test]
    fn track_gain_is_bypassed_only_on_the_actual_bit_perfect_route() {
        let locked = -7.5;
        // Shared -> bit-perfect DAC -> ordinary USB mixer/shared fallback.
        assert_eq!([false, true, false].map(|route| super::routed_gain(locked, route)), [locked, 0.0, locked]);
        assert_eq!(super::routed_gain(f32::NAN, false), 0.0);
    }

    #[test]
    fn a_seek_preserves_the_gain_on_the_actual_pcm_source() {
        use rodio::Source;
        use std::time::Duration;
        let wav = tone();
        let stream = Stream::new(Some(wav.len() as u64));
        stream.push(&wav);
        stream.finish();
        let mut original = Decoded::open(&stream).unwrap();
        let factor = 10.0f32.powf(-7.5 / 20.0);
        let mut scaled = Decoded::open(&stream).unwrap().amplify(factor);
        for millis in [270, 1_400, 420] {
            let at = Duration::from_millis(millis);
            original.try_seek(at).unwrap();
            scaled.try_seek(at).unwrap();
            let a: Vec<_> = original.by_ref().take(1000).collect();
            let b: Vec<_> = scaled.by_ref().take(1000).collect();
            assert_eq!((a.len(), b.len()), (1000, 1000));
            assert!(a.iter().zip(b).all(|(x, y)| (x * factor - y).abs() < 1e-6));
        }
    }

    #[test]
    fn a_resampled_song_keeps_its_channels_and_has_no_clicks() {
        let wav = tone();
        let stream = Stream::new(Some(wav.len() as u64));
        stream.push(&wav);
        stream.finish();
        let decoded = Decoded::open(&stream).expect("a WAV decodes");
        let mut out = Vec::new();
        for sample in UniformSourceIterator::<_, f32>::new(decoded, 2, 48_000) {
            out.push(sample);
        }
        let left: Vec<f32> = out.chunks_exact(2).map(|frame| frame[0]).collect();
        let swapped = out.chunks_exact(2).filter(|frame| (frame[1] - frame[0] / 2.0).abs() > 0.01).count();
        let clicks = left.windows(3).filter(|w| (w[2] - 2.0 * w[1] + w[0]).abs() > 0.02).count();
        assert!(left.len() > 90_000, "{} frames", left.len());
        assert_eq!((swapped, clicks), (0, 0));
    }

    #[test]
    fn sink_track_queue_through_dynamic_mixer_matches_continuous_resampling() {
        use rodio::{dynamic_mixer, Sink};

        let wav = tone();
        let stream = Stream::new(Some(wav.len() as u64));
        stream.push(&wav);
        stream.finish();

        // Reference: continuous UniformSourceIterator from 44.1 kHz stereo to 48 kHz stereo.
        let reference: Vec<f32> = UniformSourceIterator::<_, f32>::new(
            Decoded::open(&stream).expect("reference WAV decodes"),
            2,
            48_000,
        )
        .collect();

        // Full playback chain: Decoded -> Sink -> TrackQueue -> DynamicMixer(2, 48_000).
        let source = Decoded::open(&stream).expect("playback WAV decodes");
        let (channels, rate) = (source.channels, source.rate);
        let (controller, mut mixer_rx) = dynamic_mixer::mixer::<f32>(2, 48_000);
        let (sink, queue) = Sink::new_idle();
        super::append_track(&sink, source, 1.0, 0.0, false);
        controller.add(super::TrackQueue::new(queue, channels, rate));

        let mut actual = Vec::with_capacity(reference.len());
        for _ in 0..reference.len() {
            actual.push(mixer_rx.next().unwrap_or(0.0));
        }

        // Compare every active stereo frame prior to the final frame (on the
        // very last frame, a live `Sink` transitions smoothly into trailing
        // `Zero` silence rather than terminating abruptly).
        let compared = reference.len() - 2;
        let (max_idx, max_diff) = actual[..compared]
            .iter()
            .zip(&reference[..compared])
            .enumerate()
            .map(|(i, (a, b))| (i, (a - b).abs()))
            .fold((0usize, 0.0f32), |(bi, bd), (i, d)| if d > bd { (i, d) } else { (bi, bd) });
        assert!(
            max_diff < 1e-6,
            "Sink -> TrackQueue -> DynamicMixer diverged at idx={max_idx}/{compared} (actual={}, ref={}): max_diff={max_diff}",
            actual[max_idx],
            reference[max_idx],
        );

        let left: Vec<f32> = actual.chunks_exact(2).map(|frame| frame[0]).collect();
        let swapped = actual
            .chunks_exact(2)
            .filter(|frame| (frame[1] - frame[0] / 2.0).abs() > 0.01)
            .count();
        let clicks = left
            .windows(3)
            .filter(|w| (w[2] - 2.0 * w[1] + w[0]).abs() > 0.02)
            .count();
        assert_eq!((swapped, clicks), (0, 0));

        // Also verify start_paused -> play() keeps exact continuous resampling with no leading click.
        let paused_source = Decoded::open(&stream).expect("paused WAV decodes");
        let (p_ch, p_rate) = (paused_source.channels, paused_source.rate);
        let (p_ctrl, mut p_mixer) = dynamic_mixer::mixer::<f32>(2, 48_000);
        let (p_sink, p_queue) = Sink::new_idle();
        super::append_track(&p_sink, paused_source, 1.0, 0.0, true);
        p_ctrl.add(super::TrackQueue::new(p_queue, p_ch, p_rate));

        // Pull some silence while paused, then unpause and pull the song.
        for _ in 0..2_048 {
            assert_eq!(p_mixer.next().unwrap_or(1.0), 0.0);
        }
        p_sink.play();
        let resumed: Vec<f32> = (0..16_000).map(|_| p_mixer.next().unwrap_or(0.0)).collect();
        // Skip the initial paused frames until `Sink`'s 5 ms periodic_access
        // unpauses playback (plus 1 onset frame where 0.0 transitions to the
        // rising 440 Hz slope), then verify zero channel swaps and zero clicks.
        let onset = resumed
            .chunks_exact(2)
            .position(|frame| frame[0].abs() > 1e-4)
            .expect("resumed sink produces audio");
        let active_frames: Vec<&[f32]> = resumed.chunks_exact(2).skip(onset + 1).collect();
        assert!(active_frames.len() > 4_000, "only {} active frames", active_frames.len());
        let r_left: Vec<f32> = active_frames.iter().map(|frame| frame[0]).collect();
        let r_swapped = active_frames
            .iter()
            .filter(|frame| (frame[1] - frame[0] / 2.0).abs() > 0.01)
            .count();
        let r_clicks = r_left
            .windows(3)
            .filter(|w| (w[2] - 2.0 * w[1] + w[0]).abs() > 0.02)
            .count();
        assert_eq!((r_swapped, r_clicks), (0, 0));
    }

    #[test]
    fn soft_limiter_is_transparent_below_knee_and_caps_hot_transients() {
        for x in [-0.79, -0.5, -0.1, 0.0, 0.1, 0.5, 0.79] {
            assert_eq!(super::soft_limit_sample(x), x);
        }
        assert_eq!(super::soft_limit_sample(f32::NAN), 0.0);
        assert_eq!(super::soft_limit_sample(f32::INFINITY), 0.0);
        assert_eq!(super::soft_limit_sample(f32::NEG_INFINITY), 0.0);

        let mut prev = 0.0f32;
        for x in [0.794, 0.85, 1.0, 1.5] {
            let y = super::soft_limit_sample(x);
            assert!(y > prev && y <= 0.944_061, "x={x} -> y={y}");
            assert!((super::soft_limit_sample(-x) + y).abs() < 1e-6);
            prev = y;
        }
        for x in [2.0, 10.0] {
            let y = super::soft_limit_sample(x);
            assert!(y >= prev && y <= 0.944_061, "x={x} -> y={y}");
            assert!((super::soft_limit_sample(-x) + y).abs() < 1e-6);
            prev = y;
        }
    }

    #[test]
    fn peak_limited_source_preserves_seek_linear_body_and_bounds_boosted_peaks() {
        use rodio::Source;
        use std::time::Duration;
        let wav = tone();
        let stream = Stream::new(Some(wav.len() as u64));
        stream.push(&wav);
        stream.finish();

        // +3 dB keeps tone() below -2 dBFS, so every sample stays exact 1:1 linear after seek.
        let linear_factor = 10.0f32.powf(3.0 / 20.0);
        let mut original = Decoded::open(&stream).unwrap();
        let mut boosted = super::PeakLimitedSource::new(Decoded::open(&stream).unwrap(), linear_factor);
        assert_eq!(boosted.channels(), original.channels());
        assert_eq!(boosted.sample_rate(), original.sample_rate());
        assert_eq!(boosted.total_duration(), original.total_duration());
        let at = Duration::from_millis(300);
        original.try_seek(at).unwrap();
        boosted.try_seek(at).unwrap();
        let a: Vec<_> = original.by_ref().take(1000).collect();
        let b: Vec<_> = boosted.by_ref().take(1000).collect();
        assert!(a.iter().zip(b).all(|(x, y)| (x * linear_factor - y).abs() < 1e-6));

        // +9 dB pushes left channel peaks above 0 dBFS; soft limiter bounds them strictly below -0.5 dBFS.
        let hot_factor = 10.0f32.powf(9.0 / 20.0);
        let hot = super::PeakLimitedSource::new(Decoded::open(&stream).unwrap(), hot_factor);
        let samples: Vec<f32> = hot.take(2000).collect();
        let peak = samples.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(peak > 0.85 && peak <= 0.944_061, "unexpected limited peak {peak}");
    }

    #[test]
    fn local_file_stream_reads_and_seeks_directly_without_deleting_source() {
        use rodio::Source;
        use std::time::Duration;

        let wav = tone();
        let path = std::env::temp_dir().join(format!(
            "enji-local-stream-test-{}-{:016x}.wav",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::write(&path, &wav).unwrap();

        let stream = Stream::from_local(path.clone(), wav.len() as u64);
        let mut decoded = Decoded::open(&stream).expect("local WAV decodes directly from file");
        decoded.try_seek(Duration::from_millis(500)).unwrap();
        let samples: Vec<f32> = decoded.take(1024).collect();
        assert_eq!(samples.len(), 1024);

        let complete = stream.open_complete().expect("local file exposes complete reader");
        assert_eq!(complete.len(), wav.len() as u64);
        drop(complete);
        drop(stream);

        // Local source files must NEVER be unlinked when Stream drops.
        assert!(path.exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn streaming_reader_waits_for_progressive_chunks_and_cleans_up_temp_file() {
        use std::io::{Read, Seek, SeekFrom};

        let payload: Vec<u8> = (0..(150 * 1024usize)).map(|i| (i % 251) as u8).collect();
        let stream = Stream::new(Some(payload.len() as u64));
        let temp_path = stream.backing_path().unwrap();
        assert!(temp_path.exists());

        let producer = stream.clone();
        let expected = payload.clone();
        let writer = std::thread::spawn(move || {
            for chunk in expected.chunks(19 * 1024) {
                producer.push(chunk);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            producer.finish();
        });

        let mut reader = stream.reader();
        let mut received = Vec::new();
        reader.read_to_end(&mut received).unwrap();
        assert_eq!(received, payload);

        // Backward seek across the 64 KiB read window must serve exact bytes.
        reader.seek(SeekFrom::Start(1234)).unwrap();
        let mut slice = [0u8; 256];
        reader.read_exact(&mut slice).unwrap();
        assert_eq!(&slice[..], &payload[1234..1234 + 256]);

        // SeekFrom::End also resolves cleanly once total is known.
        reader.seek(SeekFrom::End(-64)).unwrap();
        let mut tail = [0u8; 64];
        reader.read_exact(&mut tail).unwrap();
        assert_eq!(&tail[..], &payload[payload.len() - 64..]);

        writer.join().unwrap();
        drop(reader);
        drop(stream);
        assert!(!temp_path.exists());
    }

    #[test]
    fn lazy_audio_defers_thread_until_play_and_preserves_settings() {
        let audio = super::Audio::start(0.6, false);
        assert!(audio.inner.lock().unwrap().commands.is_none());

        audio.volume(0.35);
        audio.exclusive(false);
        audio.pause();
        audio.resume();
        audio.seek(12.5);
        audio.stop();
        audio.stop_sync();

        let inner = audio.inner.lock().unwrap();
        assert!(inner.commands.is_none(), "idle audio must not spawn OS output thread before play()");
        assert!((inner.volume - 0.35).abs() < 1e-6);
        assert!(!inner.exclusive);
        assert!(!audio.playing());
        assert_eq!(audio.position(), 0.0);
    }

    /// Decodes a real AV3A file named by `ENJI_AV3A_FILE`: configuration,
    /// samples, a seek into the track and a seek past its end. Ignored so the
    /// suite needs no fixture; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "needs ENJI_AV3A_FILE pointing to a real AV3A file"]
    fn decodes_a_local_av3a_file() {
        use rodio::Source;
        use std::time::Duration;
        let Ok(path) = std::env::var("ENJI_AV3A_FILE") else { return };
        let assets_dir = std::env::var("ENJI_AV3A_ASSETS_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| super::av3a::assets_dir());
        super::av3a::load_assets_from_dir(&assets_dir).expect("load AV3A normative assets");
        super::av3a::set_enabled(true);
        let len = std::fs::metadata(&path).unwrap().len();
        let stream = Stream::from_local(std::path::PathBuf::from(&path), len);
        assert!(super::av3a::is_av3a(&stream));
        let mut source = super::open_track(&stream).unwrap();
        let (rate, channels) = (source.sample_rate(), source.channels());
        let total = source.total_duration().unwrap();
        let want = rate as usize * usize::from(channels) * 2;
        let mut square = 0.0f64;
        for _ in 0..want {
            let sample = source.next().unwrap();
            assert!((-1.0..=1.0).contains(&sample));
            square += f64::from(sample) * f64::from(sample);
        }
        let rms = (square / want as f64).sqrt();
        assert!(rms > 0.0001, "silent AV3A output");
        // A seek lands on the target frame and keeps producing samples.
        source.try_seek(Duration::from_secs(100)).unwrap();
        let after: Vec<f32> = (0..rate as usize * usize::from(channels)).map(|_| source.next().unwrap()).collect();
        assert!(after.iter().any(|sample| *sample != 0.0));
        let peak = after.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        let square = after.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / after.len() as f64;
        println!(
            "AV3A: {rate} Hz {channels}ch total {total:?}, first 2 s rms {rms:.4}, at 100 s rms {:.4} peak {peak:.4}",
            square.sqrt()
        );
        source.try_seek(Duration::from_secs_f64(total.as_secs_f64() + 5.0)).unwrap();
        assert!(source.next().is_none());

        // The same file through the progressive stream an online song uses,
        // pushed by another thread while the source opens.
        let progressive = Stream::new(Some(len));
        let feeder_stream = progressive.clone();
        let feeder_path = path.clone();
        let feeder = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let bytes = std::fs::read(&feeder_path).unwrap();
            for chunk in bytes.chunks(64 * 1024) {
                feeder_stream.push(chunk);
            }
            feeder_stream.finish();
        });
        let mut live = super::open_track(&progressive).unwrap();
        let first: Vec<f32> = (0..rate as usize * usize::from(channels)).map(|_| live.next().unwrap()).collect();
        assert!(first.iter().any(|sample| *sample != 0.0));
        live.try_seek(Duration::from_secs(200)).unwrap();
        let later: Vec<f32> = (0..rate as usize * usize::from(channels)).map(|_| live.next().unwrap()).collect();
        assert!(later.iter().any(|sample| *sample != 0.0));
        println!("AV3A progressive stream: opened before the file was pushed, first second and a seek to 200 s decoded");
        drop(live);
        feeder.join().unwrap();
    }

    #[test]
    fn buffered_source_hands_prefetched_pcm_to_the_output() {
        use std::time::{Duration, Instant};
        let wav = tone();
        let stream = Stream::new(Some(wav.len() as u64));
        stream.push(&wav);
        stream.finish();
        // Pull more than one chunk (8192 samples) so this verifies both the
        // initial prefetch and chunks transferred across `enji-decode`.
        let sample_count = 20_000usize;
        let direct: Vec<f32> = Decoded::open(&stream).unwrap().take(sample_count).collect();
        let (mut buffered, handle) = super::BufferedSource::spawn(super::open_track(&stream).unwrap(), true);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if buffered.shared.state.lock().unwrap().ready.len() >= 3 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let played: Vec<f32> = (0..sample_count).map(|_| buffered.next().unwrap()).collect();
        assert_eq!(direct, played);
        assert_eq!(handle.underrun_duration(), Duration::ZERO);
    }

    #[test]
    fn buffered_source_never_blocks_and_preserves_channel_alignment() {
        use std::collections::VecDeque;
        use std::sync::{
            atomic::{AtomicU64, Ordering},
            Arc, Condvar, Mutex,
        };
        use std::time::{Duration, Instant};

        let make_empty = |channels: u16, rate: u32| {
            let shared = Arc::new(super::DecodeShared {
                state: Mutex::new(super::QueueState {
                    ready: VecDeque::new(),
                    recycled: Vec::with_capacity(super::PCM_RECYCLE_CAP),
                    seek_generation: 0,
                    seek_target: Duration::ZERO,
                    stopped: false,
                    exited: false,
                }),
                producer_cv: Condvar::new(),
                exit_cv: Condvar::new(),
                underrun_frames: AtomicU64::new(0),
                rate,
            });
            let source = super::BufferedSource {
                shared: Arc::clone(&shared),
                current: Vec::new(),
                at: 0,
                silent_remaining: 0,
                eof: false,
                generation: 0,
                beat_generation: 0,
                meter: super::PlaybackMeter::new(channels, rate),
                channels,
                rate,
                total: None,
            };
            (source, shared)
        };

        // Stereo underrun must complete the full 2-sample silent frame before
        // pulling the newly arrived chunk, preventing permanent L/R swap.
        let (mut stereo, shared) = make_empty(2, 48_000);
        let start = Instant::now();
        assert_eq!(stereo.next(), Some(0.0));
        assert!(start.elapsed() < Duration::from_millis(50), "empty queue must yield silence, not wait");
        assert_eq!(shared.underrun_frames.load(Ordering::Acquire), 1);

        shared.state.lock().unwrap().ready.push_back(super::QueueItem::Chunk {
            generation: 0,
            samples: vec![0.5, -0.5, 0.25, -0.25],
        });
        assert_eq!(stereo.next(), Some(0.0), "second channel of underrun frame must stay silent");
        let resumed: Vec<f32> = (0..4).map(|_| stereo.next().unwrap()).collect();
        assert_eq!(resumed, vec![0.5, -0.5, 0.25, -0.25]);

        shared.state.lock().unwrap().ready.push_back(super::QueueItem::Eof { generation: 0 });
        assert_eq!(stereo.next(), None);

        // 5.1 (6-channel): chunk size stays frame-aligned and underrun emits all 6 channels.
        assert_eq!(super::chunk_samples_for(6) % 6, 0);
        assert_eq!(super::chunk_samples_for(6), 8190);
        let (mut surround, shared6) = make_empty(6, 48_000);
        assert_eq!(surround.next(), Some(0.0));
        shared6.state.lock().unwrap().ready.push_back(super::QueueItem::Chunk {
            generation: 0,
            samples: vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6],
        });
        let rest_of_silent_frame: Vec<f32> = (0..5).map(|_| surround.next().unwrap()).collect();
        assert_eq!(rest_of_silent_frame, vec![0.0; 5]);
        let next_frame: Vec<f32> = (0..6).map(|_| surround.next().unwrap()).collect();
        assert_eq!(next_frame, vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6]);
    }

    #[test]
    fn buffered_source_seek_returns_immediately_and_resumes_decoding() {
        use rodio::Source;
        use std::time::{Duration, Instant};
        let wav = tone();
        let stream = Stream::new(Some(wav.len() as u64));
        stream.push(&wav);
        stream.finish();
        let (mut buffered, _handle) = super::BufferedSource::spawn(super::open_track(&stream).unwrap(), true);
        let _: Vec<f32> = (0..2048).map(|_| buffered.next().unwrap()).collect();
        let start = Instant::now();
        buffered.try_seek(Duration::from_millis(1_000)).unwrap();
        assert!(start.elapsed() < Duration::from_millis(50), "seek must be a quick request, not decode on the callback");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut collected = Vec::with_capacity(20_000);
        while collected.len() < 20_000 && Instant::now() < deadline {
            if let Some(sample) = buffered.next() {
                collected.push(sample);
            } else {
                break;
            }
            if collected.len() % 4096 == 0 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        assert_eq!(collected.len(), 20_000, "source ended or stalled after seek");
        assert!(collected.iter().any(|&s| s != 0.0), "decoder did not resume after seek");
        let swapped = collected
            .chunks_exact(2)
            .filter(|frame| (frame[1] - frame[0] / 2.0).abs() > 0.01)
            .count();
        assert_eq!(swapped, 0, "channel alignment broke across async seek refill");
    }

    #[test]
    fn buffered_source_seek_recovers_after_decoder_reaches_eof() {
        use rodio::Source;
        use std::time::{Duration, Instant};
        let wav = tone();
        let stream = Stream::new(Some(wav.len() as u64));
        stream.push(&wav);
        stream.finish();
        let (mut buffered, _handle) = super::BufferedSource::spawn(super::open_track(&stream).unwrap(), true);

        // Wait until the background decoder finishes the entire 2-second WAV
        // and enqueues EOF while playback is still near the beginning.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut reached_eof = false;
        while Instant::now() < deadline {
            let state = buffered.shared.state.lock().unwrap();
            if state.ready.iter().any(|item| matches!(item, super::QueueItem::Eof { generation: 0 })) {
                reached_eof = true;
                break;
            }
            drop(state);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(reached_eof, "background decoder did not reach EOF in time");

        let _: Vec<f32> = (0..1024).map(|_| buffered.next().unwrap()).collect();
        buffered.try_seek(Duration::from_millis(500)).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let state = buffered.shared.state.lock().unwrap();
            if state.ready.iter().any(|item| matches!(item, super::QueueItem::Chunk { generation: 1, .. })) {
                break;
            }
            drop(state);
            std::thread::sleep(Duration::from_millis(2));
        }

        let after: Vec<f32> = (0..16_384).map(|_| buffered.next().expect("must not end early after seek")).collect();
        assert!(after.iter().any(|&s| s != 0.0), "no audio decoded after seeking back from EOF");
        let swapped = after
            .chunks_exact(2)
            .filter(|frame| (frame[1] - frame[0] / 2.0).abs() > 0.01)
            .count();
        assert_eq!(swapped, 0, "channel alignment broke after seeking back from EOF");
    }

    #[test]
    fn buffered_source_stop_and_wait_releases_decoder_and_file_handle() {
        use std::time::Duration;
        let wav = tone();
        let path = std::env::temp_dir().join(format!(
            "enji-buffered-stop-test-{}-{:016x}.wav",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::write(&path, &wav).unwrap();

        let stream = Stream::from_local(path.clone(), wav.len() as u64);
        let (_buffered, handle) = super::BufferedSource::spawn(super::open_track(&stream).unwrap(), true);
        handle.stop_and_wait(Duration::from_secs(1));
        assert!(handle.shared.state.lock().unwrap().exited, "decoder thread did not exit on stop_and_wait");

        drop(stream);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn follow_beat_only_wakes_on_state_change() {
        super::follow_beat(true);
        let tap = super::BEAT_TAP.get().expect("beat tap initialized");
        let after_on = tap.wake_count();
        for _ in 0..5 {
            super::follow_beat(true);
        }
        assert_eq!(tap.wake_count(), after_on, "repeated follow_beat(true) must not wake worker");

        super::follow_beat(false);
        let after_off = tap.wake_count();
        assert_eq!(after_off, after_on + 1);
        for _ in 0..5 {
            super::follow_beat(false);
        }
        assert_eq!(tap.wake_count(), after_off, "repeated follow_beat(false) must not wake worker");
    }
}
