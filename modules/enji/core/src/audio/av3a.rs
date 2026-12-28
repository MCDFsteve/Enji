//! AV3A (臻音全景声) playback: an AVS3-P3 track in an MP4 container, decoded
//! by the pure-Rust `avs3a` crate on its own worker thread and folded down to
//! stereo for this player's output.
//!
//! The worker reads compressed samples straight from the song's `Stream`, so
//! playback starts as soon as the MP4 index and the frames it needs have been
//! downloaded. A seek resets the decoder and replays its warm-up frames,
//! dropping the PCM before the target frame. The worker never runs on the
//! output callback: it hands over bounded stereo chunks through a channel.

use super::Stream;
use avs3a::header::{ChannelConfig, CodecProfile};
use avs3a::{BuiltinDecoder, Mp4FrameReader};
use rodio::Source;
use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::Duration,
};

/// Stereo chunks the worker may run ahead of the output; one chunk is one
/// compressed frame.
const BUFFERED_CHUNKS: usize = 8;
/// How long the worker sleeps between polls of the control or a full channel.
const POLL: Duration = Duration::from_millis(4);
const OUTPUT_CHANNELS: usize = 2;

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

/// What the audio thread asks the worker to do.
#[derive(Default)]
struct Control {
    /// The latest requested seek: generation and target PCM frame.
    seek: Mutex<Option<(u64, u64)>>,
    stop: AtomicBool,
}

impl Control {
    fn requested(&self) -> Option<(u64, u64)> {
        self.seek.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    fn is_seeking(&self) -> bool {
        self.seek.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A stereo fold-down source over one AV3A track. Its `next` pulls decoded
/// chunks from the worker; `try_seek` waits for the worker to reset, replay
/// its warm-up frames and acknowledge the new generation.
pub(super) struct Av3a {
    rate: u32,
    total_frames: u64,
    total: Option<Duration>,
    rx: Receiver<Event>,
    control: Arc<Control>,
    buf: VecDeque<f32>,
    generation: u64,
    eof: bool,
}

/// Whether `stream` is an MP4 whose AV3A track can be read. The index is read
/// from a fresh reader and the media data is seeked over; an MP4 of another
/// kind falls through to symphonia. NetEase's AV3A files put `moov` before
/// `mdat`, so this only waits for the first bytes of a progressive stream.
pub(super) fn is_av3a(stream: &Stream) -> bool {
    use std::io::Read;
    let mut head = [0u8; avs3a::mp4::ISO_BMFF_SNIFF_BYTES];
    let mut reader = stream.reader();
    let mut have = 0;
    while have < head.len() {
        match reader.read(&mut head[have..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => have += n,
        }
    }
    if !avs3a::is_iso_bmff(&head) {
        return false;
    }
    let mut reader = stream.reader();
    avs3a::Av3aTrack::read_from(&mut reader).is_ok()
}

impl Av3a {
    /// Index and configure the AV3A track in `stream` on the worker thread,
    /// then return the source.
    pub(super) fn open(stream: &Stream) -> Result<Self, String> {
        let control = Arc::new(Control::default());
        let (tx, rx) = mpsc::sync_channel::<Event>(BUFFERED_CHUNKS + 1);
        let stream = stream.clone();
        let worker_control = Arc::clone(&control);
        thread::Builder::new()
            .name("enji-av3a".into())
            .spawn(move || work(stream, worker_control, tx))
            .map_err(|error| format!("无法启动 AV3A 解码线程：{error}"))?;
        match rx.recv() {
            Ok(Event::Ready(config)) => {
                let total = (config.rate > 0 && config.total_frames > 0)
                    .then(|| Duration::from_secs_f64(config.total_frames as f64 / f64::from(config.rate)));
                Ok(Self {
                    rate: config.rate,
                    total_frames: config.total_frames,
                    total,
                    rx,
                    control,
                    buf: VecDeque::new(),
                    generation: 0,
                    eof: false,
                })
            }
            Ok(Event::Failed(message)) => {
                control.stop.store(true, Ordering::Relaxed);
                Err(message)
            }
            Ok(_) => Err("AV3A 解码线程返回了意外的消息".into()),
            Err(_) => Err("AV3A 解码线程没有启动".into()),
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
            match self.rx.recv() {
                Ok(Event::Chunk(samples)) => self.buf.extend(samples),
                Ok(Event::Ended) => {
                    self.eof = true;
                    return None;
                }
                Ok(Event::Failed(message)) => {
                    eprintln!("enji-av3a: {message}");
                    self.eof = true;
                    return None;
                }
                Ok(Event::Seeked(_)) | Ok(Event::Ready(_)) => {}
                Err(_) => {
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
        self.eof = false;
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        *self.control.seek.lock().unwrap_or_else(|e| e.into_inner()) = Some((generation, target));
        loop {
            match self.rx.recv() {
                Ok(Event::Seeked(ack)) if ack == generation => {
                    self.eof = target >= self.total_frames;
                    return Ok(());
                }
                Ok(Event::Seeked(_)) | Ok(Event::Chunk(_)) | Ok(Event::Ended) | Ok(Event::Ready(_)) => {}
                Ok(Event::Failed(message)) => {
                    return Err(rodio::source::SeekError::Other(Box::new(io::Error::other(message))));
                }
                Err(_) => {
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
        // The worker checks this between frames and while a channel is full;
        // the receiver itself drops with the struct. It is not joined here so
        // the output callback never waits on a network read.
        self.control.stop.store(true, Ordering::Relaxed);
    }
}

/// The worker's body: report failures to the source, then end the thread.
fn work(stream: Stream, control: Arc<Control>, tx: SyncSender<Event>) {
    if let Err(message) = decode_track(stream, &control, &tx) {
        let mut event = Event::Failed(message);
        loop {
            if control.stopping() {
                return;
            }
            match tx.try_send(event) {
                Ok(()) => return,
                Err(TrySendError::Full(back)) => {
                    event = back;
                    thread::sleep(POLL);
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

/// Where a seek lands: the sample that holds the target frame and how many
/// PCM frames of it to drop before it.
struct SeekPlan {
    target_sample: usize,
    skip_frames: u64,
    at_end: bool,
}

fn decode_track(stream: Stream, control: &Control, tx: &SyncSender<Event>) -> Result<(), String> {
    let mut reader = Mp4FrameReader::open(stream.reader())
        .map_err(|error| format!("无法读取 AV3A 容器：{error}"))?;
    let timescale = u64::from(reader.track().timescale());
    if timescale == 0 {
        return Err("AV3A 轨道缺少时间刻度".into());
    }
    let first = reader
        .next_frame()
        .map_err(|error| format!("无法读取 AV3A 帧：{error}"))?
        .ok_or_else(|| "AV3A 轨道没有音频帧".to_string())?;
    let mut decoder =
        BuiltinDecoder::configure(first.header()).map_err(|error| format!("无法配置 AV3A 解码器：{error}"))?;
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
    let mut pcm = vec![0.0f32; decoder.sample_count().map_err(|error| format!("AV3A 帧长无效：{error}"))?];
    if !send_blocking(tx, control, Event::Ready(Config { rate, total_frames })) {
        return Ok(());
    }

    let mut first = Some(first);
    let mut pending: Option<SeekPlan> = None;
    let mut at_end = false;
    let mut ended = false;
    loop {
        if control.stopping() {
            return Ok(());
        }
        if let Some((generation, target)) = control.requested() {
            first = None;
            match plan_seek(&mut reader, &mut decoder, rate, total_frames, timescale, target) {
                Ok(plan) => {
                    at_end = plan.at_end;
                    ended = false;
                    pending = (!plan.at_end).then_some(plan);
                    if !send_blocking(tx, control, Event::Seeked(generation)) {
                        return Ok(());
                    }
                    continue;
                }
                Err(message) => {
                    send_blocking(tx, control, Event::Failed(message));
                    return Ok(());
                }
            }
        }
        if at_end {
            if !ended {
                if !send_blocking(tx, control, Event::Ended) {
                    return Ok(());
                }
                ended = true;
            }
            thread::sleep(POLL);
            continue;
        }
        let next = match first.take() {
            Some(frame) => Some((0usize, frame)),
            None => {
                let index = reader.position();
                match reader.next_frame() {
                    Ok(frame) => frame.map(|frame| (index, frame)),
                    Err(error) => {
                        send_blocking(tx, control, Event::Failed(format!("读取 AV3A 帧失败：{error}")));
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
            send_blocking(tx, control, Event::Failed(format!("AV3A 解码失败：{error}")));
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
        if !send_chunk(tx, control, Event::Chunk(stereo)) {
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
        reader.seek_to_sample(sample_count).map_err(|error| format!("AV3A 跳转失败：{error}"))?;
        decoder.reset().map_err(|error| format!("AV3A 解码器重置失败：{error}"))?;
        return Ok(SeekPlan { target_sample: sample_count, skip_frames: 0, at_end: true });
    }
    let tick = target.checked_mul(timescale).ok_or_else(|| "AV3A 跳转溢出".to_string())? / u64::from(rate);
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
    reader.seek_to_sample(start_sample).map_err(|error| format!("AV3A 跳转失败：{error}"))?;
    decoder.reset().map_err(|error| format!("AV3A 解码器重置失败：{error}"))?;
    Ok(SeekPlan { target_sample, skip_frames, at_end: false })
}

/// Wait for room while the output drains. Used for the few events the source
/// is waiting for (configuration, seek acknowledgement, end, failure).
fn send_blocking(tx: &SyncSender<Event>, control: &Control, mut event: Event) -> bool {
    loop {
        if control.stopping() {
            return false;
        }
        match tx.try_send(event) {
            Ok(()) => return true,
            Err(TrySendError::Full(back)) => {
                event = back;
                thread::sleep(POLL);
            }
            Err(TrySendError::Disconnected(_)) => return false,
        }
    }
}

/// Like `send_blocking`, but a pending seek drops the chunk and returns to
/// the loop, which handles the seek before decoding more.
fn send_chunk(tx: &SyncSender<Event>, control: &Control, mut event: Event) -> bool {
    loop {
        if control.stopping() {
            return false;
        }
        if control.is_seeking() {
            return true;
        }
        match tx.try_send(event) {
            Ok(()) => return true,
            Err(TrySendError::Full(back)) => {
                event = back;
                thread::sleep(POLL);
            }
            Err(TrySendError::Disconnected(_)) => return false,
        }
    }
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

/// A conservative Lo/Ro stereo fold-down: every bed channel (center, LFE,
/// surrounds and heights) contributes, and the weights are scaled so their
/// sum cannot clip. `avs3a`'s float output is in PCM16 units; the output is
/// interleaved stereo f32 in [-1, 1].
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
    let scale = left.iter().sum::<f32>().max(right.iter().sum::<f32>()).max(1.0) * 32768.0;
    let mut out = Vec::with_capacity(samples.len() / channels * OUTPUT_CHANNELS);
    for frame in samples.chunks_exact(channels) {
        let l = frame.iter().zip(&left).map(|(sample, weight)| sample * weight).sum::<f32>() / scale;
        let r = frame.iter().zip(&right).map(|(sample, weight)| sample * weight).sum::<f32>() / scale;
        out.push(l.clamp(-1.0, 1.0));
        out.push(r.clamp(-1.0, 1.0));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::fold_down;
    use avs3a::header::ChannelConfig;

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
                assert!(out[0] > 0.0 || out[1] > 0.0, "{layout:?} dropped channel {channel}");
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
    fn a_full_scale_fold_down_cannot_clip() {
        let pcm = vec![32768.0f32; 12];
        let out = fold_down(&pcm, ChannelConfig::Mc7_1_4);
        assert!(out.iter().all(|sample| (-1.0..=1.0).contains(sample)));
    }
}
