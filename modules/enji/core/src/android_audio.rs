//! The shared audio output on Android. `rodio`'s default `OutputStream` routes
//! through `cpal` -> `oboe` -> native `AAudio` with `AAUDIO_SESSION_ID_NONE`,
//! `AAUDIO_SPATIALIZATION_BEHAVIOR_NEVER`, and no `AudioEffect` session
//! broadcasts, which prevents OEM sound processors (such as Xiaomi HyperOS
//! sound effects / Dolby / Mi Sound) and third-party system equalizers from
//! attaching to playback.
//!
//! Driving Android's standard `android.media.AudioTrack` with
//! `USAGE_MEDIA` + `CONTENT_TYPE_MUSIC`, an allocated audio session ID, and
//! paired `ACTION_OPEN_AUDIO_EFFECT_CONTROL_SESSION` /
//! `ACTION_CLOSE_AUDIO_EFFECT_CONTROL_SESSION` broadcasts keeps playback on
//! the standard system media pipeline so system audio effects apply cleanly
//! while pausing stops the track instead of streaming silence.

/// Stereo output channels.
const CHANNELS: u16 = 2;
/// Fallback sample rate when Android does not report a native output rate.
const DEFAULT_RATE: u32 = 48_000;
/// 16-bit stereo bytes per frame (2 channels * 2 bytes).
const BYTES_PER_FRAME: i32 = 4;
/// Maximum consecutive zero-length `AudioTrack.write` returns in
/// `WRITE_BLOCKING` mode before treating the track as stalled and rebuilding.
const MAX_ZERO_WRITES: u32 = 3;

/// Parses `AudioManager.getProperty(PROPERTY_OUTPUT_SAMPLE_RATE)` and clamps
/// unreasonable values back to `DEFAULT_RATE`.
fn parse_sample_rate(raw: Option<&str>) -> u32 {
    raw.and_then(|text| text.trim().parse::<u32>().ok())
        .filter(|&rate| (8_000..=192_000).contains(&rate))
        .unwrap_or(DEFAULT_RATE)
}

/// Computes a safe `AudioTrack` buffer size in bytes: at least `min_bytes` and
/// at least ~100 ms of audio, aligned up to whole stereo 16-bit frames.
fn target_buffer_bytes(rate: u32, min_bytes: i32) -> i32 {
    let hundred_ms_frames = (rate / 10).max(1) as i64;
    let target = (hundred_ms_frames * i64::from(BYTES_PER_FRAME)).min(i64::from(i32::MAX)) as i32;
    let size = if min_bytes > 0 { min_bytes.max(target) } else { target };
    let remainder = size % BYTES_PER_FRAME;
    if remainder == 0 {
        size
    } else {
        size.saturating_add(BYTES_PER_FRAME - remainder)
    }
}

fn sample_to_i16(sample: f32) -> i16 {
    if sample.is_finite() {
        (f64::from(sample) * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
    } else {
        0
    }
}

/// Converts normalized `f32` samples from the mixer into clamped 16-bit signed
/// PCM, filling any shortfall (or non-finite sample) with silence.
fn fill_i16(samples: &mut impl Iterator<Item = f32>, out: &mut [i16]) {
    for slot in out {
        *slot = sample_to_i16(samples.next().unwrap_or(0.0));
    }
}

/// Result of writing a PCM slice to `AudioTrack.write` in `WRITE_BLOCKING` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteOutcome {
    /// Whole chunk consumed; ready to pull the next chunk from the mixer.
    Complete,
    /// Partial write; continue writing the remaining tail starting at offset.
    Continue(usize),
    /// Zero samples consumed; keep the pending PCM and retry after a short wait.
    RetryLater,
    /// Unrecoverable error or stalled track; tear down and rebuild `AudioTrack`.
    Failed,
}

fn classify_write(
    result: Result<i32, ()>,
    offset: usize,
    chunk_len: usize,
    zero_writes: &mut u32,
) -> WriteOutcome {
    let remaining = chunk_len.saturating_sub(offset);
    match result {
        Ok(written) if written > 0 => {
            *zero_writes = 0;
            let consumed = (written as usize).min(remaining);
            let next = offset + consumed;
            if next >= chunk_len {
                WriteOutcome::Complete
            } else {
                WriteOutcome::Continue(next)
            }
        }
        Ok(0) => {
            *zero_writes = zero_writes.saturating_add(1);
            if *zero_writes >= MAX_ZERO_WRITES {
                *zero_writes = 0;
                WriteOutcome::Failed
            } else {
                WriteOutcome::RetryLater
            }
        }
        _ => {
            *zero_writes = 0;
            WriteOutcome::Failed
        }
    }
}

/// Adapts stereo `f32` samples from the fixed `DynamicMixer` rate to the
/// currently open `AudioTrack`'s native sample rate. Passes samples through
/// unchanged when rates match, and linearly interpolates stereo frames when a
/// route switch changes the rebuilt track's native sample rate so an active
/// `Sink` keeps playing at the right pitch and tempo.
struct RateAdapter {
    source_rate: u32,
    target_rate: u32,
    prev: [f32; 2],
    curr: [f32; 2],
    primed: bool,
    phase: f64,
}

impl RateAdapter {
    fn new(source_rate: u32) -> Self {
        let rate = source_rate.max(1);
        Self {
            source_rate: rate,
            target_rate: rate,
            prev: [0.0; 2],
            curr: [0.0; 2],
            primed: false,
            phase: 0.0,
        }
    }

    fn set_target_rate(&mut self, target_rate: u32) {
        let next = target_rate.max(1);
        if self.target_rate != next {
            self.target_rate = next;
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.prev = [0.0; 2];
        self.curr = [0.0; 2];
        self.primed = false;
        self.phase = 0.0;
    }

    fn next_frame(samples: &mut impl Iterator<Item = f32>) -> [f32; 2] {
        let sanitize = |sample: f32| if sample.is_finite() { sample } else { 0.0 };
        let left = sanitize(samples.next().unwrap_or(0.0));
        let right = sanitize(samples.next().unwrap_or(0.0));
        [left, right]
    }

    fn fill_i16(&mut self, samples: &mut impl Iterator<Item = f32>, out: &mut [i16]) {
        if self.source_rate == self.target_rate {
            fill_i16(samples, out);
            return;
        }
        if !self.primed {
            self.prev = Self::next_frame(samples);
            self.curr = Self::next_frame(samples);
            self.phase = 0.0;
            self.primed = true;
        }
        let step = f64::from(self.source_rate) / f64::from(self.target_rate);
        for frame in out.chunks_exact_mut(CHANNELS as usize) {
            let t = self.phase as f32;
            let left = self.prev[0] + (self.curr[0] - self.prev[0]) * t;
            let right = self.prev[1] + (self.curr[1] - self.prev[1]) * t;
            frame[0] = sample_to_i16(left);
            frame[1] = sample_to_i16(right);
            self.phase += step;
            while self.phase >= 1.0 {
                self.prev = self.curr;
                self.curr = Self::next_frame(samples);
                self.phase -= 1.0;
            }
        }
    }
}

#[cfg(target_os = "android")]
pub use android::Shared;

#[cfg(target_os = "android")]
mod android {
    use super::{
        classify_write, parse_sample_rate, target_buffer_bytes, RateAdapter, WriteOutcome,
        CHANNELS, DEFAULT_RATE,
    };
    use jni::{
        objects::{GlobalRef, JObject, JShortArray, JString, JValue},
        JNIEnv, JavaVM,
    };
    use rodio::{
        dynamic_mixer::{mixer, DynamicMixer, DynamicMixerController},
        Sink,
    };
    use std::{
        sync::{mpsc, Arc, Condvar, Mutex},
        thread::JoinHandle,
        time::Duration,
    };

    /// Frames fed to `AudioTrack.write` per iteration (~10.7 ms at 48 kHz),
    /// keeping pause / seek / stop turnaround fast while `AudioTrack` itself
    /// buffers ~100 ms inside AudioFlinger.
    const CHUNK_FRAMES: usize = 512;
    const CHUNK_SAMPLES: usize = CHUNK_FRAMES * CHANNELS as usize;
    /// Backoff before retrying a transient zero-length `AudioTrack.write`.
    const ZERO_WRITE_RETRY_WAIT: Duration = Duration::from_millis(35);

    const USAGE_MEDIA: i32 = 1;
    const ATTR_CONTENT_TYPE_MUSIC: i32 = 2;
    const CHANNEL_OUT_STEREO: i32 = 12;
    const ENCODING_PCM_16BIT: i32 = 2;
    const MODE_STREAM: i32 = 1;
    const PERFORMANCE_MODE_NONE: i32 = 0;
    const AUDIO_SESSION_ID_GENERATE: i32 = 0;
    const STATE_INITIALIZED: i32 = 1;
    const WRITE_BLOCKING: i32 = 0;
    const PROPERTY_OUTPUT_SAMPLE_RATE: &str = "android.media.property.OUTPUT_SAMPLE_RATE";

    const ACTION_OPEN_AUDIO_EFFECT_CONTROL_SESSION: &str =
        "android.media.action.OPEN_AUDIO_EFFECT_CONTROL_SESSION";
    const ACTION_CLOSE_AUDIO_EFFECT_CONTROL_SESSION: &str =
        "android.media.action.CLOSE_AUDIO_EFFECT_CONTROL_SESSION";
    const EXTRA_AUDIO_SESSION: &str = "android.media.extra.AUDIO_SESSION";
    const EXTRA_PACKAGE_NAME: &str = "android.media.extra.PACKAGE_NAME";
    const EXTRA_CONTENT_TYPE: &str = "android.media.extra.CONTENT_TYPE";
    const EFFECT_CONTENT_TYPE_MUSIC: i32 = 0;

    fn message(error: impl std::fmt::Display) -> String {
        error.to_string()
    }

    fn clear_exception(env: &mut JNIEnv) {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }

    fn query_sample_rate_with(env: &mut JNIEnv, app: &JObject) -> u32 {
        let parsed = env.with_local_frame(16, |env| -> jni::errors::Result<Option<String>> {
            let service = env.new_string("audio")?;
            let manager = env
                .call_method(
                    app,
                    "getSystemService",
                    "(Ljava/lang/String;)Ljava/lang/Object;",
                    &[JValue::Object(&service)],
                )?
                .l()?;
            if manager.is_null() {
                return Ok(None);
            }
            let key = env.new_string(PROPERTY_OUTPUT_SAMPLE_RATE)?;
            let value = env
                .call_method(
                    &manager,
                    "getProperty",
                    "(Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(&key)],
                )?
                .l()?;
            if value.is_null() {
                return Ok(None);
            }
            let text = JString::from(value);
            let rust_str: String = env.get_string(&text)?.into();
            Ok(Some(rust_str))
        });
        clear_exception(env);
        parse_sample_rate(parsed.ok().flatten().as_deref())
    }

    fn query_sample_rate() -> u32 {
        let context = ndk_context::android_context();
        // SAFETY: the host supplies the process-lifetime JavaVM and global
        // application Context before the engine starts.
        let Ok(vm) = (unsafe { JavaVM::from_raw(context.vm().cast()) }) else {
            return DEFAULT_RATE;
        };
        let app = unsafe { JObject::from_raw(context.context().cast()) };
        let Ok(mut env) = vm.attach_current_thread() else {
            return DEFAULT_RATE;
        };
        query_sample_rate_with(&mut env, &app)
    }

    fn create_track(env: &mut JNIEnv, rate: u32) -> Result<(GlobalRef, i32), String> {
        let built = env.with_local_frame(32, |env| -> jni::errors::Result<Option<(GlobalRef, i32)>> {
            let min_bytes = env
                .call_static_method(
                    "android/media/AudioTrack",
                    "getMinBufferSize",
                    "(III)I",
                    &[
                        JValue::Int(rate as i32),
                        JValue::Int(CHANNEL_OUT_STEREO),
                        JValue::Int(ENCODING_PCM_16BIT),
                    ],
                )?
                .i()?;
            let buffer_bytes = target_buffer_bytes(rate, min_bytes);

            let attr_builder = env.new_object("android/media/AudioAttributes$Builder", "()V", &[])?;
            let attr_builder = env
                .call_method(
                    &attr_builder,
                    "setUsage",
                    "(I)Landroid/media/AudioAttributes$Builder;",
                    &[JValue::Int(USAGE_MEDIA)],
                )?
                .l()?;
            let attr_builder = env
                .call_method(
                    &attr_builder,
                    "setContentType",
                    "(I)Landroid/media/AudioAttributes$Builder;",
                    &[JValue::Int(ATTR_CONTENT_TYPE_MUSIC)],
                )?
                .l()?;
            let attributes = env
                .call_method(&attr_builder, "build", "()Landroid/media/AudioAttributes;", &[])?
                .l()?;

            let fmt_builder = env.new_object("android/media/AudioFormat$Builder", "()V", &[])?;
            let fmt_builder = env
                .call_method(
                    &fmt_builder,
                    "setSampleRate",
                    "(I)Landroid/media/AudioFormat$Builder;",
                    &[JValue::Int(rate as i32)],
                )?
                .l()?;
            let fmt_builder = env
                .call_method(
                    &fmt_builder,
                    "setChannelMask",
                    "(I)Landroid/media/AudioFormat$Builder;",
                    &[JValue::Int(CHANNEL_OUT_STEREO)],
                )?
                .l()?;
            let fmt_builder = env
                .call_method(
                    &fmt_builder,
                    "setEncoding",
                    "(I)Landroid/media/AudioFormat$Builder;",
                    &[JValue::Int(ENCODING_PCM_16BIT)],
                )?
                .l()?;
            let format = env
                .call_method(&fmt_builder, "build", "()Landroid/media/AudioFormat;", &[])?
                .l()?;

            let builder = env.new_object("android/media/AudioTrack$Builder", "()V", &[])?;
            let builder = env
                .call_method(
                    &builder,
                    "setAudioAttributes",
                    "(Landroid/media/AudioAttributes;)Landroid/media/AudioTrack$Builder;",
                    &[JValue::Object(&attributes)],
                )?
                .l()?;
            let builder = env
                .call_method(
                    &builder,
                    "setAudioFormat",
                    "(Landroid/media/AudioFormat;)Landroid/media/AudioTrack$Builder;",
                    &[JValue::Object(&format)],
                )?
                .l()?;
            let builder = env
                .call_method(
                    &builder,
                    "setBufferSizeInBytes",
                    "(I)Landroid/media/AudioTrack$Builder;",
                    &[JValue::Int(buffer_bytes)],
                )?
                .l()?;
            let builder = env
                .call_method(
                    &builder,
                    "setTransferMode",
                    "(I)Landroid/media/AudioTrack$Builder;",
                    &[JValue::Int(MODE_STREAM)],
                )?
                .l()?;
            let builder = env
                .call_method(
                    &builder,
                    "setPerformanceMode",
                    "(I)Landroid/media/AudioTrack$Builder;",
                    &[JValue::Int(PERFORMANCE_MODE_NONE)],
                )?
                .l()?;
            let builder = env
                .call_method(
                    &builder,
                    "setSessionId",
                    "(I)Landroid/media/AudioTrack$Builder;",
                    &[JValue::Int(AUDIO_SESSION_ID_GENERATE)],
                )?
                .l()?;
            let track = env
                .call_method(&builder, "build", "()Landroid/media/AudioTrack;", &[])?
                .l()?;

            let state = env.call_method(&track, "getState", "()I", &[])?.i()?;
            if state != STATE_INITIALIZED {
                let _ = env.call_method(&track, "release", "()V", &[]);
                return Ok(None);
            }
            let session_id = env.call_method(&track, "getAudioSessionId", "()I", &[])?.i()?;
            let global = env.new_global_ref(&track)?;
            Ok(Some((global, session_id)))
        });
        clear_exception(env);
        match built {
            Ok(Some(pair)) => Ok(pair),
            Ok(None) => Err("AudioTrack 初始化失败".into()),
            Err(err) => Err(message(err)),
        }
    }

    fn open_track(
        env: &mut JNIEnv,
        preferred_rate: u32,
    ) -> Result<((GlobalRef, i32), u32), String> {
        match create_track(env, preferred_rate) {
            Ok(pair) => Ok((pair, preferred_rate)),
            Err(_) if preferred_rate != DEFAULT_RATE => {
                create_track(env, DEFAULT_RATE).map(|pair| (pair, DEFAULT_RATE))
            }
            Err(err) => Err(err),
        }
    }

    fn send_effect_session(env: &mut JNIEnv, app: &JObject, session_id: i32, open: bool) {
        if session_id <= 0 {
            return;
        }
        let _ = env.with_local_frame(24, |env| -> jni::errors::Result<()> {
            let action = env.new_string(if open {
                ACTION_OPEN_AUDIO_EFFECT_CONTROL_SESSION
            } else {
                ACTION_CLOSE_AUDIO_EFFECT_CONTROL_SESSION
            })?;
            let intent = env.new_object(
                "android/content/Intent",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&action)],
            )?;
            let extra_session = env.new_string(EXTRA_AUDIO_SESSION)?;
            let _ = env.call_method(
                &intent,
                "putExtra",
                "(Ljava/lang/String;I)Landroid/content/Intent;",
                &[JValue::Object(&extra_session), JValue::Int(session_id)],
            )?;
            let package = env
                .call_method(app, "getPackageName", "()Ljava/lang/String;", &[])?
                .l()?;
            let extra_package = env.new_string(EXTRA_PACKAGE_NAME)?;
            let _ = env.call_method(
                &intent,
                "putExtra",
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&extra_package), JValue::Object(&package)],
            )?;
            if open {
                let extra_type = env.new_string(EXTRA_CONTENT_TYPE)?;
                let _ = env.call_method(
                    &intent,
                    "putExtra",
                    "(Ljava/lang/String;I)Landroid/content/Intent;",
                    &[JValue::Object(&extra_type), JValue::Int(EFFECT_CONTENT_TYPE_MUSIC)],
                )?;
            }
            env.call_method(
                app,
                "sendBroadcast",
                "(Landroid/content/Intent;)V",
                &[JValue::Object(&intent)],
            )?;
            Ok(())
        });
        clear_exception(env);
    }

    fn call_void(env: &mut JNIEnv, track: &GlobalRef, method: &str) -> bool {
        let ok = env.call_method(track.as_obj(), method, "()V", &[]).is_ok();
        clear_exception(env);
        ok
    }

    fn write_pcm(
        env: &mut JNIEnv,
        track: &GlobalRef,
        pcm_array: &JShortArray,
        pcm: &[i16],
    ) -> Result<i32, ()> {
        if pcm.is_empty() {
            return Ok(0);
        }
        if env.set_short_array_region(pcm_array, 0, pcm).is_err() {
            clear_exception(env);
            return Err(());
        }
        let array_obj: &JObject = pcm_array.as_ref();
        let result = env
            .call_method(
                track.as_obj(),
                "write",
                "([SIII)I",
                &[
                    JValue::Object(array_obj),
                    JValue::Int(0),
                    JValue::Int(pcm.len() as i32),
                    JValue::Int(WRITE_BLOCKING),
                ],
            )
            .and_then(|value| value.i());
        clear_exception(env);
        result.map_err(|_| ())
    }

    fn close_track(
        env: &mut JNIEnv,
        app: &JObject,
        track: &GlobalRef,
        session_id: i32,
        track_playing: &mut bool,
        effect_open: &mut bool,
    ) {
        if *track_playing {
            let _ = call_void(env, track, "pause");
            let _ = call_void(env, track, "flush");
            *track_playing = false;
        }
        let _ = call_void(env, track, "stop");
        if *effect_open {
            send_effect_session(env, app, session_id, false);
            *effect_open = false;
        }
        let _ = call_void(env, track, "release");
    }

    struct ControlState {
        running: bool,
        muted: bool,
        flush: bool,
        stop: bool,
        alive: bool,
    }

    /// The shared Android `AudioTrack` output, owned by the audio thread.
    pub struct Shared {
        controller: Arc<DynamicMixerController<f32>>,
        control: Arc<(Mutex<ControlState>, Condvar)>,
        thread: Option<JoinHandle<()>>,
    }

    impl Shared {
        pub fn open() -> Result<Shared, String> {
            let rate = query_sample_rate();
            let (controller, source) = mixer::<f32>(CHANNELS, rate);
            let control = Arc::new((
                Mutex::new(ControlState {
                    running: false,
                    muted: false,
                    flush: false,
                    stop: false,
                    alive: true,
                }),
                Condvar::new(),
            ));
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
            let thread_control = control.clone();
            let thread = std::thread::Builder::new()
                .name("enji-android-audio".into())
                .spawn(move || render_loop(rate, source, thread_control, ready_tx))
                .map_err(|e| format!("无法启动音频输出线程：{e}"))?;

            match ready_rx.recv() {
                Ok(Ok(())) => Ok(Shared {
                    controller,
                    control,
                    thread: Some(thread),
                }),
                Ok(Err(err)) => {
                    let _ = thread.join();
                    Err(err)
                }
                Err(_) => {
                    let _ = thread.join();
                    Err("音频输出线程意外退出".into())
                }
            }
        }

        /// A sink playing through the shared `AudioTrack`.
        pub fn sink(&self) -> Sink {
            let (sink, queue) = Sink::new_idle();
            self.controller.add(queue);
            let (lock, condvar) = &*self.control;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.flush = true;
            condvar.notify_all();
            sink
        }

        /// Resumes `AudioTrack` playback and opens the system audio effect session.
        pub fn wake(&self) -> bool {
            let (lock, condvar) = &*self.control;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            if !state.alive {
                return false;
            }
            state.running = true;
            condvar.notify_all();
            true
        }

        /// Pauses `AudioTrack` and closes the active audio effect session.
        pub fn rest(&self) {
            let (lock, condvar) = &*self.control;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.running = false;
            condvar.notify_all();
        }

        /// Consumes mixer samples silently without playing audio (used while
        /// seeking a paused `Sink`).
        pub fn mute(&self, on: bool) {
            let (lock, condvar) = &*self.control;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.muted = on;
            condvar.notify_all();
        }
    }

    impl Drop for Shared {
        fn drop(&mut self) {
            {
                let (lock, condvar) = &*self.control;
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                state.stop = true;
                state.running = false;
                condvar.notify_all();
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn render_loop(
        rate: u32,
        mut source: DynamicMixer<f32>,
        control: Arc<(Mutex<ControlState>, Condvar)>,
        ready: mpsc::SyncSender<Result<(), String>>,
    ) {
        let context = ndk_context::android_context();
        // SAFETY: the host supplies the process-lifetime JavaVM and global
        // application Context before the engine starts.
        let vm = match unsafe { JavaVM::from_raw(context.vm().cast()) } {
            Ok(vm) => vm,
            Err(err) => {
                let _ = ready.send(Err(message(err)));
                return;
            }
        };
        let app = unsafe { JObject::from_raw(context.context().cast()) };
        let mut env = match vm.attach_current_thread() {
            Ok(env) => env,
            Err(err) => {
                let _ = ready.send(Err(message(err)));
                return;
            }
        };
        let pcm_array = match env.new_short_array(CHUNK_SAMPLES as i32) {
            Ok(array) => array,
            Err(err) => {
                clear_exception(&mut env);
                let _ = ready.send(Err(message(err)));
                return;
            }
        };
        let (mut current, initial_active_rate) = match open_track(&mut env, rate) {
            Ok((pair, active_rate)) => (Some(pair), active_rate),
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        };
        let _ = ready.send(Ok(()));

        let mut pcm = [0i16; CHUNK_SAMPLES];
        let mut has_pending = false;
        let mut pending_offset = 0usize;
        let mut zero_writes = 0u32;
        let mut adapter = RateAdapter::new(rate);
        adapter.set_target_rate(initial_active_rate);
        let mut track_playing = false;
        let mut effect_open = false;
        let mut needs_flush = false;
        let (lock, condvar) = &*control;

        loop {
            let (running, muted, stop, do_flush) = {
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                if state.stop {
                    (false, false, true, false)
                } else if !state.running {
                    (false, state.muted, false, false)
                } else if state.muted {
                    (true, true, false, false)
                } else {
                    let flush = std::mem::take(&mut state.flush) || std::mem::take(&mut needs_flush);
                    (true, false, false, flush)
                }
            };

            if stop {
                break;
            }

            if !running {
                has_pending = false;
                pending_offset = 0;
                zero_writes = 0;
                if let Some((track, session_id)) = &current {
                    if track_playing {
                        let _ = call_void(&mut env, track, "pause");
                        track_playing = false;
                    }
                    if effect_open {
                        send_effect_session(&mut env, &app, *session_id, false);
                        effect_open = false;
                    }
                }
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                while !state.running && !state.stop {
                    state = condvar.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                continue;
            }

            if muted {
                needs_flush = true;
                has_pending = false;
                pending_offset = 0;
                zero_writes = 0;
                adapter.reset();
                if let Some((track, session_id)) = &current {
                    if track_playing {
                        let _ = call_void(&mut env, track, "pause");
                        track_playing = false;
                    }
                    if effect_open {
                        send_effect_session(&mut env, &app, *session_id, false);
                        effect_open = false;
                    }
                }
                for _ in 0..CHUNK_SAMPLES {
                    let _ = source.next();
                }
                let state = lock.lock().unwrap_or_else(|e| e.into_inner());
                if state.running && state.muted && !state.stop {
                    let _ = condvar.wait_timeout(state, Duration::from_millis(2));
                }
                continue;
            }

            if current.is_none() {
                has_pending = false;
                pending_offset = 0;
                zero_writes = 0;
                let refreshed_rate = query_sample_rate_with(&mut env, &app);
                match open_track(&mut env, refreshed_rate) {
                    Ok((pair, active_rate)) => {
                        adapter.set_target_rate(active_rate);
                        adapter.reset();
                        current = Some(pair);
                    }
                    Err(_) => {
                        let state = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if state.running && !state.stop {
                            let _ = condvar.wait_timeout(state, Duration::from_millis(100));
                        }
                        continue;
                    }
                }
            }

            let mut failed = false;
            let mut retry_wait = false;
            if let Some((track, session_id)) = &current {
                if do_flush {
                    has_pending = false;
                    pending_offset = 0;
                    zero_writes = 0;
                    adapter.reset();
                    if track_playing {
                        let _ = call_void(&mut env, track, "pause");
                        track_playing = false;
                    }
                    let _ = call_void(&mut env, track, "flush");
                }
                if !effect_open {
                    send_effect_session(&mut env, &app, *session_id, true);
                    effect_open = true;
                }
                if !track_playing {
                    if call_void(&mut env, track, "play") {
                        track_playing = true;
                    } else {
                        failed = true;
                    }
                }
                if !failed {
                    if !has_pending {
                        adapter.fill_i16(&mut source, &mut pcm);
                        pending_offset = 0;
                        has_pending = true;
                    }
                    let written = write_pcm(&mut env, track, &pcm_array, &pcm[pending_offset..]);
                    match classify_write(written, pending_offset, pcm.len(), &mut zero_writes) {
                        WriteOutcome::Complete => {
                            has_pending = false;
                            pending_offset = 0;
                        }
                        WriteOutcome::Continue(next) => {
                            pending_offset = next;
                        }
                        WriteOutcome::RetryLater => {
                            retry_wait = true;
                        }
                        WriteOutcome::Failed => {
                            failed = true;
                        }
                    }
                }
            }

            if failed {
                has_pending = false;
                pending_offset = 0;
                zero_writes = 0;
                if let Some((track, session_id)) = current.take() {
                    close_track(&mut env, &app, &track, session_id, &mut track_playing, &mut effect_open);
                }
                let state = lock.lock().unwrap_or_else(|e| e.into_inner());
                if state.running && !state.stop {
                    let _ = condvar.wait_timeout(state, Duration::from_millis(100));
                }
            } else if retry_wait {
                let state = lock.lock().unwrap_or_else(|e| e.into_inner());
                if state.running && !state.muted && !state.stop {
                    let _ = condvar.wait_timeout(state, ZERO_WRITE_RETRY_WAIT);
                }
            }
        }

        if let Some((track, session_id)) = current.take() {
            close_track(&mut env, &app, &track, session_id, &mut track_playing, &mut effect_open);
        }
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.alive = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        classify_write, fill_i16, parse_sample_rate, target_buffer_bytes, RateAdapter,
        WriteOutcome, BYTES_PER_FRAME, DEFAULT_RATE, MAX_ZERO_WRITES,
    };

    #[test]
    fn sample_rate_uses_valid_system_property_and_falls_back_otherwise() {
        assert_eq!(parse_sample_rate(Some("48000")), 48_000);
        assert_eq!(parse_sample_rate(Some(" 44100\n")), 44_100);
        assert_eq!(parse_sample_rate(Some("96000")), 96_000);
        assert_eq!(parse_sample_rate(None), DEFAULT_RATE);
        assert_eq!(parse_sample_rate(Some("")), DEFAULT_RATE);
        assert_eq!(parse_sample_rate(Some("0")), DEFAULT_RATE);
        assert_eq!(parse_sample_rate(Some("999999")), DEFAULT_RATE);
    }

    #[test]
    fn buffer_size_respects_minimum_duration_and_frame_alignment() {
        let forty_eight = target_buffer_bytes(48_000, 4_096);
        assert_eq!(forty_eight, 19_200);
        assert_eq!(forty_eight % BYTES_PER_FRAME, 0);

        let bigger_min = target_buffer_bytes(48_000, 24_001);
        assert_eq!(bigger_min, 24_004);
        assert_eq!(bigger_min % BYTES_PER_FRAME, 0);

        let invalid_min = target_buffer_bytes(44_100, -2);
        assert_eq!(invalid_min, 17_640);
        assert_eq!(invalid_min % BYTES_PER_FRAME, 0);
    }

    #[test]
    fn float_samples_clamp_and_sanitize_non_finite_values() {
        let mut out = [99i16; 6];
        fill_i16(&mut [0.0, 1.0, -1.0, 2.5, f32::NAN].into_iter(), &mut out);
        assert_eq!(out, [0, i16::MAX, i16::MIN, i16::MAX, 0, 0]);
    }

    #[test]
    fn write_classification_handles_partial_transient_zero_and_stalled_writes() {
        let mut zeros = 0;
        assert_eq!(classify_write(Ok(1024), 0, 1024, &mut zeros), WriteOutcome::Complete);
        assert_eq!(zeros, 0);

        // Partial write advances offset and finishes on the tail.
        assert_eq!(classify_write(Ok(400), 0, 1024, &mut zeros), WriteOutcome::Continue(400));
        assert_eq!(classify_write(Ok(624), 400, 1024, &mut zeros), WriteOutcome::Complete);
        assert_eq!(zeros, 0);

        // Transient zero writes retry without failing, then reset once progress resumes.
        for expected in 1..MAX_ZERO_WRITES {
            assert_eq!(classify_write(Ok(0), 0, 1024, &mut zeros), WriteOutcome::RetryLater);
            assert_eq!(zeros, expected);
        }
        assert_eq!(classify_write(Ok(512), 0, 1024, &mut zeros), WriteOutcome::Continue(512));
        assert_eq!(zeros, 0);

        // Reaching MAX_ZERO_WRITES consecutive zero returns marks the track failed.
        for _ in 1..MAX_ZERO_WRITES {
            assert_eq!(classify_write(Ok(0), 512, 1024, &mut zeros), WriteOutcome::RetryLater);
        }
        assert_eq!(classify_write(Ok(0), 512, 1024, &mut zeros), WriteOutcome::Failed);
        assert_eq!(zeros, 0);

        // Negative AudioTrack error codes and JNI exceptions fail immediately.
        assert_eq!(classify_write(Ok(-6), 0, 1024, &mut zeros), WriteOutcome::Failed);
        assert_eq!(classify_write(Err(()), 0, 1024, &mut zeros), WriteOutcome::Failed);
    }

    #[test]
    fn rate_adapter_passes_through_matching_rates_and_resamples_cleanly() {
        // Matching rates stay bit-identical to `fill_i16`.
        let input = [0.25f32, -0.25, 0.5, -0.5, 1.0, -1.0];
        let mut direct = [0i16; 6];
        let mut adapted = [0i16; 6];
        fill_i16(&mut input.into_iter(), &mut direct);
        let mut adapter = RateAdapter::new(48_000);
        adapter.fill_i16(&mut input.into_iter(), &mut adapted);
        assert_eq!(adapted, direct);

        // Resampling 48 kHz -> 44.1 kHz across multiple chunks keeps stereo
        // channel balance and smooth sine continuity without boundary clicks.
        let mut sine = (0..60_000u32).flat_map(|i| {
            let left = (f64::from(i) / 48_000.0 * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5;
            [left, left * 0.5]
        });
        adapter.set_target_rate(44_100);
        let mut out = Vec::with_capacity(44_100 * 2);
        let mut chunk = [0i16; 1024];
        for _ in 0..80 {
            adapter.fill_i16(&mut sine, &mut chunk);
            out.extend_from_slice(&chunk);
        }
        let frames = out.chunks_exact(2).collect::<Vec<_>>();
        let bad_balance = frames
            .iter()
            .filter(|f| (f32::from(f[1]) - f32::from(f[0]) * 0.5).abs() > 2.0)
            .count();
        let left: Vec<f32> = frames.iter().map(|f| f32::from(f[0]) / 32_768.0).collect();
        let clicks = left.windows(3).filter(|w| (w[2] - 2.0 * w[1] + w[0]).abs() > 0.02).count();
        assert_eq!((bad_balance, clicks), (0, 0));

        // Switching back to 48 kHz restores passthrough cleanly.
        adapter.set_target_rate(48_000);
        let mut again = [0i16; 6];
        adapter.fill_i16(&mut input.into_iter(), &mut again);
        assert_eq!(again, direct);
    }
}
