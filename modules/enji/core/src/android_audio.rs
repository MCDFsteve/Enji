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

/// Converts normalized `f32` samples from the mixer into clamped 16-bit signed
/// PCM, filling any shortfall (or non-finite sample) with silence.
fn fill_i16(samples: &mut impl Iterator<Item = f32>, out: &mut [i16]) {
    for slot in out {
        let sample = samples.next().unwrap_or(0.0);
        *slot = if sample.is_finite() {
            (f64::from(sample) * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
        } else {
            0
        };
    }
}

#[cfg(target_os = "android")]
pub use android::Shared;

#[cfg(target_os = "android")]
mod android {
    use super::{fill_i16, parse_sample_rate, target_buffer_bytes, CHANNELS, DEFAULT_RATE};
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
        let parsed = env.with_local_frame(16, |env| -> jni::errors::Result<Option<String>> {
            let service = env.new_string("audio")?;
            let manager = env
                .call_method(
                    &app,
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
        clear_exception(&mut env);
        parse_sample_rate(parsed.ok().flatten().as_deref())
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
        let mut current = match create_track(&mut env, rate) {
            Ok(pair) => Some(pair),
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        };
        let _ = ready.send(Ok(()));

        let mut pcm = [0i16; CHUNK_SAMPLES];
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
                match create_track(&mut env, rate) {
                    Ok(pair) => current = Some(pair),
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
            if let Some((track, session_id)) = &current {
                if do_flush {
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
                    fill_i16(&mut source, &mut pcm);
                    match write_pcm(&mut env, track, &pcm_array, &pcm) {
                        Ok(written) if written >= 0 => {}
                        _ => failed = true,
                    }
                }
            }

            if failed {
                if let Some((track, session_id)) = current.take() {
                    close_track(&mut env, &app, &track, session_id, &mut track_playing, &mut effect_open);
                }
                let state = lock.lock().unwrap_or_else(|e| e.into_inner());
                if state.running && !state.stop {
                    let _ = condvar.wait_timeout(state, Duration::from_millis(100));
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
    use super::{fill_i16, parse_sample_rate, target_buffer_bytes, BYTES_PER_FRAME, DEFAULT_RATE};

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
}
