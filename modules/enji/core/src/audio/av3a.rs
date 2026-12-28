//! AV3A (臻音全景声) playback: an AVS3-P3 track in an MP4 container, decoded
//! by the pure-Rust `avs3a` crate on its own worker thread and folded down to
//! stereo for this player's output.
//!
//! Enji compiles `avs3a` with `default-features = false` so no UWA-licensed
//! normative data files are embedded in Enji's binaries. Instead, when the user
//! installs and enables the `enji.av3a` plugin, Enji downloads the four
//! normative data files (~145 KiB total), verifies each file's exact length and
//! SHA-256 digest, caches them under the plugin's directory, and installs them
//! into `avs3a` at runtime.

use super::{AudioMeter, Stream};
use aimes_plugin_mirror_client::{is_html_content_type, looks_like_html, verify_sha256};
use avs3a::header::{ChannelConfig, CodecProfile};
use avs3a::{Av3aTrack, BuiltinDecoder, Mp4FrameReader, RuntimeAssets};
use rodio::Source;
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// Official plugin ID that activates AV3A (臻音全景声) playback and owns the
/// downloaded normative asset files.
pub(crate) const PLUGIN_ID: &str = "enji.av3a";

/// Stereo chunks the worker may run ahead of the output; one chunk is one
/// compressed frame.
const BUFFERED_CHUNKS: usize = 8;
const OUTPUT_CHANNELS: usize = 2;
/// Maximum `moov` box size read directly during non-blocking progressive sniff.
const MAX_SNIFF_MOOV_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum top-level MP4 boxes scanned before giving up on a progressive stream.
const MAX_SNIFF_BOXES: usize = 16;

const UPSTREAM_REV: &str = "c3dee09e746ce35fef288ce185007f69f9aec14d";

#[derive(Clone, Copy)]
pub(crate) struct AssetSpec {
    pub file: &'static str,
    pub len: usize,
    pub sha256: &'static str,
}

pub(crate) const ASSET_SPECS: [AssetSpec; 4] = [
    AssetSpec {
        file: "avs3a_hyper_model.bin",
        len: 79_930,
        sha256: "55d56a17dbfa22da21f2fa945ebe13824d246fe8b2669a63e0440316282ae068",
    },
    AssetSpec {
        file: "avs3a_fd_tables.bin",
        len: 43_968,
        sha256: "6b8e25a332edf722c81c494c85ab57d90f145d1524fd808e01333e1c9a6d39d5",
    },
    AssetSpec {
        file: "avs3a_mcr_rotations.bin",
        len: 18_432,
        sha256: "9fe0ece1f78509f66847b9b31c60efed6a2185b5ee533e0b17e66cf3b5df61bc",
    },
    AssetSpec {
        file: "avs3a_hoa_spatial_tables.bin",
        len: 6_400,
        sha256: "641e93f65c86376815560119d6704064d33528ecddd331bab133f189164aec50",
    },
];

static ENABLED: AtomicBool = AtomicBool::new(false);
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

fn last_error_slot() -> &'static Mutex<Option<String>> {
    static LAST_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    LAST_ERROR.get_or_init(|| Mutex::new(None))
}

pub(crate) fn assets_dir() -> PathBuf {
    crate::plugins::dir().join(PLUGIN_ID).join("assets")
}

pub(crate) fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Release);
    if !on {
        set_last_error(None);
    }
}

pub(crate) fn is_enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

pub(crate) fn is_downloading() -> bool {
    DOWNLOADING.load(Ordering::Acquire)
}

pub(crate) fn set_downloading(busy: bool) {
    DOWNLOADING.store(busy, Ordering::Release);
}

pub(crate) fn set_last_error(error: Option<String>) {
    *last_error_slot().lock().unwrap_or_else(|e| e.into_inner()) = error;
}

/// Whether the `enji.av3a` plugin is enabled AND the four normative assets have
/// been verified and loaded into memory.
pub(crate) fn is_ready() -> bool {
    is_enabled() && avs3a::runtime_assets_ready()
}

/// Human-readable reason explaining why AV3A cannot decode right now.
pub(crate) fn unavailable_reason() -> String {
    if !is_enabled() {
        return "播放臻音全景声（AV3A）请先在「插件」中安装并启用「臻音全景声」插件".into();
    }
    if is_downloading() {
        return "臻音全景声解码数据正在联网下载中，请稍后再试".into();
    }
    if let Some(error) = last_error_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        return format!("臻音全景声解码数据未能就绪（{error}），请在插件页重新开关「臻音全景声」重试");
    }
    "臻音全景声解码数据尚未下载，请在插件页重新启用「臻音全景声」插件".into()
}

/// Fast check whether all four files exist with their expected lengths.
pub(crate) fn assets_present_on_disk(dir: &Path) -> bool {
    ASSET_SPECS.iter().all(|spec| {
        fs::metadata(dir.join(spec.file))
            .map(|meta| meta.is_file() && meta.len() == spec.len as u64)
            .unwrap_or(false)
    })
}

/// Read, SHA-256 verify, and install all four assets from `dir` into `avs3a`.
pub(crate) fn load_assets_from_dir(dir: &Path) -> Result<(), String> {
    let mut buffers = Vec::with_capacity(ASSET_SPECS.len());
    for spec in &ASSET_SPECS {
        let path = dir.join(spec.file);
        let bytes = fs::read(&path).map_err(|e| format!("读取 {} 失败：{e}", spec.file))?;
        if bytes.len() != spec.len {
            let _ = fs::remove_file(&path);
            return Err(format!("{} 大小异常（{} 字节）", spec.file, bytes.len()));
        }
        if let Err(err) = verify_sha256(&bytes, spec.sha256) {
            let _ = fs::remove_file(&path);
            return Err(format!("{} 校验失败：{err}", spec.file));
        }
        buffers.push(bytes);
    }
    avs3a::install_runtime_assets(RuntimeAssets {
        hyper_model: &buffers[0],
        fd_tables: &buffers[1],
        mcr_rotations: &buffers[2],
        hoa_spatial_tables: &buffers[3],
    })
    .map_err(|e| format!("装载 AV3A 规范数据失败：{e}"))?;
    set_last_error(None);
    Ok(())
}

fn asset_urls(file: &str) -> [String; 4] {
    let raw = format!(
        "https://raw.githubusercontent.com/1254qwer/avs3a-rust/{UPSTREAM_REV}/assets/{file}"
    );
    [
        format!(
            "https://cdn.jsdelivr.net/gh/1254qwer/avs3a-rust@{UPSTREAM_REV}/assets/{file}"
        ),
        raw.clone(),
        format!("https://ghfast.top/{raw}"),
        format!("https://gh-proxy.com/{raw}"),
    ]
}

async fn download_asset(http: &reqwest::Client, spec: AssetSpec) -> Result<Vec<u8>, String> {
    let mut last_err = String::new();
    for url in asset_urls(spec.file) {
        let response = match http
            .get(&url)
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            Ok(res) => res,
            Err(err) => {
                last_err = err.without_url().to_string();
                continue;
            }
        };
        if !response.status().is_success() {
            last_err = format!("HTTP {}", response.status());
            continue;
        }
        if is_html_content_type(
            response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
        ) {
            last_err = "返回了 HTML 页面".into();
            continue;
        }
        if response
            .content_length()
            .is_some_and(|len| len > (spec.len as u64).saturating_mul(2))
        {
            last_err = "文件大小超出预期".into();
            continue;
        }
        let bytes = match response.bytes().await {
            Ok(bytes) => bytes.to_vec(),
            Err(err) => {
                last_err = err.without_url().to_string();
                continue;
            }
        };
        if looks_like_html(&bytes) {
            last_err = "返回了 HTML 内容".into();
            continue;
        }
        if bytes.len() != spec.len {
            last_err = format!("大小不符（收到 {} 字节，期望 {}）", bytes.len(), spec.len);
            continue;
        }
        if let Err(err) = verify_sha256(&bytes, spec.sha256) {
            last_err = format!("SHA-256 不匹配：{err}");
            continue;
        }
        return Ok(bytes);
    }
    Err(format!("下载 {} 失败：{last_err}", spec.file))
}

/// Ensure all four normative AV3A assets exist in `dir`, downloading any
/// missing or corrupted files with SHA-256 verification, then install them into
/// `avs3a`.
pub(crate) async fn ensure_assets(http: &reqwest::Client, dir: PathBuf) -> Result<(), String> {
    if assets_present_on_disk(&dir) && load_assets_from_dir(&dir).is_ok() {
        return Ok(());
    }
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建 AV3A 数据目录：{e}"))?;
    for spec in ASSET_SPECS {
        let target = dir.join(spec.file);
        let valid_existing = fs::read(&target)
            .ok()
            .filter(|bytes| bytes.len() == spec.len && verify_sha256(bytes, spec.sha256).is_ok())
            .is_some();
        if valid_existing {
            continue;
        }
        let bytes = download_asset(http, spec).await?;
        let part = dir.join(format!(".{}.part", spec.file));
        fs::write(&part, &bytes).map_err(|e| format!("写入 {} 失败：{e}", spec.file))?;
        fs::rename(&part, &target).map_err(|e| {
            let _ = fs::remove_file(&part);
            format!("保存 {} 失败：{e}", spec.file)
        })?;
    }
    load_assets_from_dir(&dir)
}

/// What the decoder needs before any PCM is produced.
struct Config {
    rate: u32,
    total_frames: u64,
}

enum Event {
    Ready(Config),
    Chunk(Vec<f32>),
    Seeked(u64),
    Ended,
    Failed(String),
}

/// Shared synchronization state between the audio consumer and the worker
/// thread. Uses a real `Condvar` so paused or finished tracks sleep with zero
/// CPU wakeups.
#[derive(Default)]
struct Shared {
    queue: VecDeque<Event>,
    /// Latest requested seek: generation and target PCM frame.
    seek: Option<(u64, u64)>,
    stop: bool,
    worker_done: bool,
}

struct Channel {
    state: Mutex<Shared>,
    cv: Condvar,
}

impl Channel {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(Shared::default()),
            cv: Condvar::new(),
        })
    }

    fn push_control(&self, event: Event) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.stop {
            return false;
        }
        state.queue.push_back(event);
        self.cv.notify_all();
        true
    }

    /// Push a decoded PCM chunk, sleeping on the condvar while the queue is
    /// full. Returns `false` if stopped; drops the chunk and returns `true`
    /// immediately if a new seek arrives while waiting.
    fn push_chunk(&self, chunk: Vec<f32>) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if state.stop {
                return false;
            }
            if state.seek.is_some() {
                return true;
            }
            if state.queue.len() < BUFFERED_CHUNKS {
                state.queue.push_back(Event::Chunk(chunk));
                self.cv.notify_all();
                return true;
            }
            state = self.cv.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Block with zero CPU wakeups at EOF until either a seek or stop arrives.
    fn wait_after_end(&self) -> Option<(u64, u64)> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if state.stop {
                return None;
            }
            if let Some(seek) = state.seek.take() {
                return Some(seek);
            }
            state = self.cv.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn take_seek(&self) -> Option<(u64, u64)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).seek.take()
    }

    fn stopping(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).stop
    }

    fn finish_worker(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.worker_done = true;
        self.cv.notify_all();
    }

    fn recv(&self) -> Option<Event> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(event) = state.queue.pop_front() {
                self.cv.notify_all();
                return Some(event);
            }
            if state.worker_done || state.stop {
                return None;
            }
            state = self.cv.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn request_seek(&self, generation: u64, target: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.queue.retain(|event| !matches!(event, Event::Chunk(_) | Event::Ended));
        state.seek = Some((generation, target));
        self.cv.notify_all();
    }

    fn stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.stop = true;
        state.queue.clear();
        self.cv.notify_all();
    }
}

/// A stereo fold-down source over one AV3A track. Its `next` pulls decoded
/// chunks from the worker; `try_seek` waits for the worker to reset, replay
/// its warm-up frames and acknowledge the new generation.
pub(super) struct Av3a {
    rate: u32,
    total_frames: u64,
    total: Option<Duration>,
    channel: Arc<Channel>,
    buf: VecDeque<f32>,
    meter: AudioMeter,
    generation: u64,
    eof: bool,
}

fn read_exact_or_eof(reader: &mut impl Read, mut out: &mut [u8]) -> io::Result<bool> {
    while !out.is_empty() {
        match reader.read(out) {
            Ok(0) => return Ok(false),
            Ok(n) => out = &mut out[n..],
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(true)
}

/// Probe `stream` for an AV3A track without ever blocking on `SeekFrom::End(0)`
/// for progressive streams.
///
/// Ordinary MP4/M4A streams often place `moov` after `mdat` or omit
/// `Content-Length`. By walking only the leading top-level boxes and stopping
/// at `mdat` unless the stream is already complete, ordinary M4A playback falls
/// through to symphonia immediately, and AV3A streams (which put `moov` at the
/// front) only parse their container index once.
pub(super) fn probe_track(stream: &Stream) -> Option<Av3aTrack> {
    let mut reader = stream.reader();
    let mut head = [0u8; avs3a::mp4::ISO_BMFF_SNIFF_BYTES];
    if !read_exact_or_eof(&mut reader, &mut head).ok()? {
        return None;
    }
    if !avs3a::is_iso_bmff(&head) {
        return None;
    }

    reader.seek(SeekFrom::Start(0)).ok()?;
    let mut pos = 0u64;
    for _ in 0..MAX_SNIFF_BOXES {
        let mut header = [0u8; 8];
        if !read_exact_or_eof(&mut reader, &mut header).ok()? {
            return None;
        }
        let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        let kind = [header[4], header[5], header[6], header[7]];
        let (box_size, header_len) = if size32 == 1 {
            let mut ext = [0u8; 8];
            if !read_exact_or_eof(&mut reader, &mut ext).ok()? {
                return None;
            }
            (u64::from_be_bytes(ext), 16u64)
        } else if size32 == 0 {
            if stream.is_complete() {
                reader.seek(SeekFrom::Start(0)).ok()?;
                return Av3aTrack::read_from(&mut reader).ok();
            }
            return None;
        } else {
            (u64::from(size32), 8u64)
        };
        if box_size < header_len {
            return None;
        }
        if kind == *b"moov" {
            if box_size > MAX_SNIFF_MOOV_BYTES {
                return None;
            }
            let total_len = usize::try_from(box_size).ok()?;
            let mut raw = vec![0u8; total_len];
            reader.seek(SeekFrom::Start(pos)).ok()?;
            if !read_exact_or_eof(&mut reader, &mut raw).ok()? {
                return None;
            }
            return Av3aTrack::from_moov_box(&raw).ok();
        }
        if kind == *b"mdat" {
            // Do not block a progressive download waiting for a trailing `moov`
            // on an ordinary M4A/MP4 stream; complete local files still check.
            if stream.is_complete() {
                reader.seek(SeekFrom::Start(0)).ok()?;
                return Av3aTrack::read_from(&mut reader).ok();
            }
            return None;
        }
        pos = pos.checked_add(box_size)?;
        reader.seek(SeekFrom::Start(pos)).ok()?;
    }
    None
}

#[cfg(test)]
pub(super) fn is_av3a(stream: &Stream) -> bool {
    probe_track(stream).is_some()
}

impl Av3a {
    /// Configure the already-indexed AV3A track on the worker thread and return
    /// the stereo source.
    pub(super) fn open_with_track(stream: &Stream, track: Av3aTrack) -> Result<Self, String> {
        if !is_ready() {
            return Err(unavailable_reason());
        }
        let channel = Channel::new();
        let worker_channel = Arc::clone(&channel);
        let stream = stream.clone();
        thread::Builder::new()
            .name("enji-av3a".into())
            .spawn(move || work(stream, track, worker_channel))
            .map_err(|error| format!("无法启动 AV3A 解码线程：{error}"))?;
        match channel.recv() {
            Some(Event::Ready(config)) => {
                let total = (config.rate > 0 && config.total_frames > 0).then(|| {
                    Duration::from_secs_f64(config.total_frames as f64 / f64::from(config.rate))
                });
                Ok(Self {
                    rate: config.rate,
                    total_frames: config.total_frames,
                    total,
                    channel,
                    buf: VecDeque::new(),
                    meter: AudioMeter::default(),
                    generation: 0,
                    eof: false,
                })
            }
            Some(Event::Failed(message)) => {
                channel.stop();
                Err(message)
            }
            Some(_) => {
                channel.stop();
                Err("AV3A 解码线程返回了意外的消息".into())
            }
            None => Err("AV3A 解码线程没有启动".into()),
        }
    }
}

impl Iterator for Av3a {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        loop {
            if let Some(sample) = self.buf.pop_front() {
                return Some(sample);
            }
            if self.eof {
                return None;
            }
            match self.channel.recv() {
                Some(Event::Chunk(samples)) => {
                    self.meter.feed(&samples, OUTPUT_CHANNELS as u16, self.rate);
                    self.buf.extend(samples);
                }
                Some(Event::Ended) => {
                    self.eof = true;
                    return None;
                }
                Some(Event::Failed(message)) => {
                    eprintln!("enji-av3a: {message}");
                    self.eof = true;
                    return None;
                }
                Some(Event::Seeked(_)) | Some(Event::Ready(_)) => {}
                None => {
                    self.eof = true;
                    return None;
                }
            }
        }
    }
}

impl Source for Av3a {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        OUTPUT_CHANNELS as u16
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.total
    }

    fn try_seek(&mut self, at: Duration) -> Result<(), rodio::source::SeekError> {
        if self.total_frames == 0 {
            return Err(rodio::source::SeekError::Other(Box::new(io::Error::other(
                "AV3A 时长未知，无法跳转",
            ))));
        }
        let requested = at.as_secs_f64() * f64::from(self.rate);
        let target = if requested.is_finite() && requested > 0.0 {
            (requested.round() as u64).min(self.total_frames)
        } else {
            0
        };
        self.buf.clear();
        self.meter.reset();
        self.eof = false;
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.channel.request_seek(generation, target);
        loop {
            match self.channel.recv() {
                Some(Event::Seeked(ack)) if ack == generation => {
                    self.eof = target >= self.total_frames;
                    return Ok(());
                }
                Some(Event::Seeked(_))
                | Some(Event::Chunk(_))
                | Some(Event::Ended)
                | Some(Event::Ready(_)) => {}
                Some(Event::Failed(message)) => {
                    return Err(rodio::source::SeekError::Other(Box::new(io::Error::other(
                        message,
                    ))));
                }
                None => {
                    return Err(rodio::source::SeekError::Other(Box::new(io::Error::other(
                        "AV3A 解码线程已结束",
                    ))));
                }
            }
        }
    }
}

impl Drop for Av3a {
    fn drop(&mut self) {
        // Wakes the worker immediately if it is sleeping on the condvar; the
        // worker is not joined here so the output callback never waits on I/O.
        self.channel.stop();
    }
}

/// The worker's body: report failures to the source, then end the thread.
fn work(stream: Stream, track: Av3aTrack, channel: Arc<Channel>) {
    if let Err(message) = decode_track(stream, track, &channel) {
        channel.push_control(Event::Failed(message));
    }
    channel.finish_worker();
}

/// Where a seek lands: the sample that holds the target frame and how many
/// PCM frames of it to drop before it.
struct SeekPlan {
    target_sample: usize,
    skip_frames: u64,
    at_end: bool,
}

fn decode_track(stream: Stream, track: Av3aTrack, channel: &Channel) -> Result<(), String> {
    let mut reader = Mp4FrameReader::with_track(stream.reader(), track);
    let timescale = u64::from(reader.track().timescale());
    if timescale == 0 {
        return Err("AV3A 轨道缺少时间刻度".into());
    }
    let first = reader
        .next_frame()
        .map_err(|error| format!("无法读取 AV3A 帧：{error}"))?
        .ok_or_else(|| "AV3A 轨道没有音频帧".to_string())?;
    let mut decoder = BuiltinDecoder::configure(first.header())
        .map_err(|error| format!("无法配置 AV3A 解码器：{error}"))?;
    let config = decoder.config();
    if config.profile != CodecProfile::ChannelBased {
        return Err("暂不支持对象或 HOA 类型的 AV3A".into());
    }
    let Some(layout) = config.channel_config.filter(|layout| supported(*layout)) else {
        return Err("暂不支持该 AV3A 声道布局".into());
    };
    let rate = config.sample_rate;
    if rate == 0 {
        return Err("AV3A 采样率无效".into());
    }
    let total_frames = reader
        .track()
        .duration()
        .checked_mul(u64::from(rate))
        .map(|product| product / timescale)
        .ok_or_else(|| "AV3A 时长溢出".to_string())?;
    let mut pcm = vec![
        0.0f32;
        decoder
            .sample_count()
            .map_err(|error| format!("AV3A 帧长无效：{error}"))?
    ];
    if !channel.push_control(Event::Ready(Config { rate, total_frames })) {
        return Ok(());
    }

    let mut first = Some(first);
    let mut pending: Option<SeekPlan> = None;
    let mut at_end = false;
    loop {
        if channel.stopping() {
            return Ok(());
        }
        if let Some((generation, target)) = channel.take_seek() {
            first = None;
            match plan_seek(&mut reader, &mut decoder, rate, total_frames, timescale, target) {
                Ok(plan) => {
                    at_end = plan.at_end;
                    pending = (!plan.at_end).then_some(plan);
                    if !channel.push_control(Event::Seeked(generation)) {
                        return Ok(());
                    }
                    continue;
                }
                Err(message) => {
                    channel.push_control(Event::Failed(message));
                    return Ok(());
                }
            }
        }
        if at_end {
            if !channel.push_control(Event::Ended) {
                return Ok(());
            }
            // Sleep on the condvar until stopped or seeked back into the track.
            let Some((generation, target)) = channel.wait_after_end() else {
                return Ok(());
            };
            first = None;
            match plan_seek(&mut reader, &mut decoder, rate, total_frames, timescale, target) {
                Ok(plan) => {
                    at_end = plan.at_end;
                    pending = (!plan.at_end).then_some(plan);
                    if !channel.push_control(Event::Seeked(generation)) {
                        return Ok(());
                    }
                }
                Err(message) => {
                    channel.push_control(Event::Failed(message));
                    return Ok(());
                }
            }
            continue;
        }
        let next = match first.take() {
            Some(frame) => Some((0usize, frame)),
            None => {
                let index = reader.position();
                match reader.next_frame() {
                    Ok(frame) => frame.map(|frame| (index, frame)),
                    Err(error) => {
                        channel.push_control(Event::Failed(format!("读取 AV3A 帧失败：{error}")));
                        return Ok(());
                    }
                }
            }
        };
        let Some((index, frame)) = next else {
            at_end = true;
            continue;
        };
        if let Err(error) = decoder.decode_into_f32(&frame, &mut pcm) {
            channel.push_control(Event::Failed(format!("AV3A 解码失败：{error}")));
            return Ok(());
        }
        let mut stereo = fold_down(&pcm, layout);
        if let Some(plan) = &pending {
            if index < plan.target_sample {
                continue;
            }
            if index == plan.target_sample {
                let trim = usize::try_from(plan.skip_frames)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(OUTPUT_CHANNELS)
                    .min(stereo.len());
                stereo.drain(..trim);
            }
            pending = None;
        }
        if stereo.is_empty() {
            continue;
        }
        if !channel.push_chunk(stereo) {
            return Ok(());
        }
    }
}

/// Reset the decoder and position the reader to replay its warm-up frames
/// before `target`, as the container guide describes.
fn plan_seek<R: io::Read + io::Seek>(
    reader: &mut Mp4FrameReader<R>,
    decoder: &mut BuiltinDecoder,
    rate: u32,
    total_frames: u64,
    timescale: u64,
    target: u64,
) -> Result<SeekPlan, String> {
    let target = target.min(total_frames);
    let sample_count = reader.track().samples().len();
    if target >= total_frames || sample_count == 0 {
        reader
            .seek_to_sample(sample_count)
            .map_err(|error| format!("AV3A 跳转失败：{error}"))?;
        decoder
            .reset()
            .map_err(|error| format!("AV3A 解码器重置失败：{error}"))?;
        return Ok(SeekPlan {
            target_sample: sample_count,
            skip_frames: 0,
            at_end: true,
        });
    }
    let tick = target
        .checked_mul(timescale)
        .ok_or_else(|| "AV3A 跳转溢出".to_string())?
        / u64::from(rate);
    let target_sample = reader
        .track()
        .sample_at_time(tick)
        .ok_or_else(|| "AV3A 跳转失败：没有对应的帧".to_string())?;
    let start_frame = reader.track().samples()[target_sample]
        .timestamp
        .checked_mul(u64::from(rate))
        .ok_or_else(|| "AV3A 跳转溢出".to_string())?
        / timescale;
    let skip_frames = target.saturating_sub(start_frame);
    let warmup = usize::try_from(decoder.warmup_frames()).unwrap_or(usize::MAX);
    let start_sample = target_sample.saturating_sub(warmup);
    reader
        .seek_to_sample(start_sample)
        .map_err(|error| format!("AV3A 跳转失败：{error}"))?;
    decoder
        .reset()
        .map_err(|error| format!("AV3A 解码器重置失败：{error}"))?;
    Ok(SeekPlan {
        target_sample,
        skip_frames,
        at_end: false,
    })
}

/// The AV3A speaker layouts the fold-down understands.
fn supported(layout: ChannelConfig) -> bool {
    matches!(
        layout,
        ChannelConfig::Mono
            | ChannelConfig::Stereo
            | ChannelConfig::Mc4_0
            | ChannelConfig::Mc5_1
            | ChannelConfig::Mc7_1
            | ChannelConfig::Mc5_1_2
            | ChannelConfig::Mc5_1_4
            | ChannelConfig::Mc7_1_2
            | ChannelConfig::Mc7_1_4
    )
}

/// Smooth soft-knee limiter above 0.95 so RMS-normalized multi-channel beds
/// preserve natural loudness while transient peaks stay safely inside [-1, 1].
#[inline]
fn soft_limit(sample: f32) -> f32 {
    const KNEE: f32 = 0.95;
    let abs = sample.abs();
    if abs <= KNEE {
        sample
    } else {
        let excess = abs - KNEE;
        let head = 1.0 - KNEE;
        let limited = KNEE + head * (excess / (excess + head));
        limited.copysign(sample)
    }
}

/// Energy-preserving Lo/Ro stereo fold-down: every bed channel (center, LFE,
/// surrounds and heights) contributes, normalized by the L2 (RMS) weight norm
/// rather than worst-case in-phase L1 sum so 7.1.4 tracks match normal stereo
/// loudness, with a soft-knee limiter protecting transient peaks.
/// `avs3a`'s float output is in PCM16 units; output is interleaved stereo f32
/// in [-1, 1].
fn fold_down(samples: &[f32], layout: ChannelConfig) -> Vec<f32> {
    let channels = usize::from(layout.channels());
    if channels == 0 {
        return Vec::new();
    }
    let side = std::f32::consts::FRAC_1_SQRT_2;
    let mut left = vec![0.0f32; channels];
    let mut right = vec![0.0f32; channels];
    if channels == 1 {
        left[0] = 1.0;
        right[0] = 1.0;
    } else {
        left[0] = 1.0;
        right[1] = 1.0;
        if channels == 4 {
            left[2] = side;
            right[3] = side;
        } else if channels > 2 {
            left[2] = side;
            right[2] = side;
            left[3] = 0.25;
            right[3] = 0.25;
            for channel in 4..channels {
                if channel % 2 == 0 {
                    left[channel] = side;
                } else {
                    right[channel] = side;
                }
            }
        }
    }
    let left_rms = left.iter().map(|w| w * w).sum::<f32>().sqrt();
    let right_rms = right.iter().map(|w| w * w).sum::<f32>().sqrt();
    let scale = left_rms.max(right_rms).max(1.0) * 32768.0;
    let mut out = Vec::with_capacity(samples.len() / channels * OUTPUT_CHANNELS);
    for frame in samples.chunks_exact(channels) {
        let l = frame
            .iter()
            .zip(&left)
            .map(|(sample, weight)| sample * weight)
            .sum::<f32>()
            / scale;
        let r = frame
            .iter()
            .zip(&right)
            .map(|(sample, weight)| sample * weight)
            .sum::<f32>()
            / scale;
        out.push(soft_limit(l));
        out.push(soft_limit(r));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Channel, Event, Stream, fold_down, is_av3a};
    use avs3a::header::ChannelConfig;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn every_bed_channel_reaches_stereo() {
        for layout in [
            ChannelConfig::Mono,
            ChannelConfig::Stereo,
            ChannelConfig::Mc4_0,
            ChannelConfig::Mc5_1,
            ChannelConfig::Mc5_1_2,
            ChannelConfig::Mc5_1_4,
            ChannelConfig::Mc7_1_2,
            ChannelConfig::Mc7_1_4,
        ] {
            let channels = usize::from(layout.channels());
            for channel in 0..channels {
                let mut pcm = vec![0.0f32; channels];
                pcm[channel] = 32768.0;
                let out = fold_down(&pcm, layout);
                assert_eq!(out.len(), 2);
                assert!(
                    out[0] > 0.0 || out[1] > 0.0,
                    "{layout:?} dropped channel {channel}"
                );
                assert!(out[0] <= 1.0 && out[1] <= 1.0);
            }
        }
    }

    #[test]
    fn stereo_keeps_its_channels_and_level() {
        let out = fold_down(&[16384.0, -8192.0], ChannelConfig::Stereo);
        assert_eq!(out, vec![0.5, -0.25]);
    }

    #[test]
    fn a_full_scale_fold_down_cannot_clip_and_keeps_healthy_level() {
        let pcm = vec![32768.0f32; 12];
        let out = fold_down(&pcm, ChannelConfig::Mc7_1_4);
        assert!(out.iter().all(|sample| (-1.0..=1.0).contains(sample)));
        // Single full-scale front-left signal in 7.1.4 stays above -6 dB (> 0.5)
        // instead of collapsing by -13.6 dB.
        let mut solo_left = vec![0.0f32; 12];
        solo_left[0] = 32768.0;
        let out = fold_down(&solo_left, ChannelConfig::Mc7_1_4);
        assert!(out[0] > 0.5 && out[0] <= 1.0, "got {}", out[0]);
    }

    #[test]
    fn progressive_mp4_with_leading_mdat_does_not_block_probe() {
        // Build a progressive stream without Content-Length whose `ftyp` is
        // immediately followed by `mdat` (ordinary M4A with trailing `moov`).
        let stream = Stream::new(None);
        let mut prefix = Vec::new();
        // ftyp box: 20 bytes
        prefix.extend_from_slice(&20u32.to_be_bytes());
        prefix.extend_from_slice(b"ftypM4A \x00\x00\x00\x00M4A ");
        // mdat box header claiming 10 MiB (never finished)
        prefix.extend_from_slice(&(10u32 * 1024 * 1024).to_be_bytes());
        prefix.extend_from_slice(b"mdat");
        prefix.extend_from_slice(&[0u8; 64]);
        stream.push(&prefix);

        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_flag = Arc::clone(&done);
        let probe_stream = stream.clone();
        let handle = std::thread::spawn(move || {
            let detected = is_av3a(&probe_stream);
            done_flag.store(true, std::sync::atomic::Ordering::Release);
            detected
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            done.load(std::sync::atomic::Ordering::Acquire),
            "is_av3a blocked on progressive MP4 with leading mdat"
        );
        assert!(!handle.join().unwrap());
    }

    #[test]
    fn condvar_channel_wakes_seek_and_stop_immediately() {
        let channel = Channel::new();
        let worker_ch = Arc::clone(&channel);
        let handle = std::thread::spawn(move || {
            // Simulate reaching EOF and sleeping on condvar until seek arrives.
            let seek = worker_ch.wait_after_end();
            assert_eq!(seek, Some((1, 44100)));
            assert!(worker_ch.push_control(Event::Seeked(1)));
            // Sleep again until stop wakes us.
            assert_eq!(worker_ch.wait_after_end(), None);
        });
        channel.request_seek(1, 44100);
        assert!(matches!(channel.recv(), Some(Event::Seeked(1))));
        channel.stop();
        handle.join().unwrap();
    }

    #[tokio::test]
    #[ignore = "downloads the four AV3A normative assets from upstream"]
    async fn downloads_and_installs_normative_assets_from_upstream() {
        let dir = std::env::temp_dir().join(format!("enji-av3a-assets-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let http = reqwest::Client::builder()
            .user_agent("Enji-av3a-assets-test")
            .build()
            .unwrap();
        super::ensure_assets(&http, dir.clone()).await.unwrap();
        assert!(super::assets_present_on_disk(&dir));
        assert!(avs3a::runtime_assets_ready());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
