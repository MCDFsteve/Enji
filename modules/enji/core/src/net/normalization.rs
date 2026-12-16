//! Track measurements and policy decisions have different lifetimes: a measurement describes
//! an encode, a plugin hint also depends on that plugin's version and settings, and the
//! gain sent to the output is frozen for one play. None of them is the user's volume.
use super::Job;
use crate::{audio::{loudness::{self, Cache, Info}, Stream}, store};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    collections::{HashMap, VecDeque}, fs, io::Read,
    sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, Ordering}, mpsc::{self, SyncSender}},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc::UnboundedSender, watch};

pub(super) fn digest(value: &[u8]) -> String {
    Sha1::digest(value).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Build a strong HTTP validator key without embedding signed CDN URLs that rotate
/// every request. Reject weak validators (`W/...`) and bind to `content_length` when known.
fn etag_key_from(id: i64, tag: &str, content_length: Option<u64>) -> Option<String> {
    if id <= 0 { return None; }
    let tag = tag.trim();
    if tag.len() < 3 || !tag.starts_with('"') || !tag.ends_with('"') { return None; }
    Some(format!("http:{}", digest(json!([id, "etag", tag, content_length]).to_string().as_bytes())))
}

pub(super) fn etag_key(id: i64, response: &reqwest::Response) -> Option<String> {
    let tag = response.headers().get(reqwest::header::ETAG)?.to_str().ok()?;
    etag_key_from(id, tag, response_length(response))
}

fn whole_content_range_total(header: &str) -> Option<u64> {
    let (unit, spec) = header.trim().split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") { return None; }
    let (bounds, total) = spec.trim().split_once('/')?;
    let (start, end) = bounds.split_once('-')?;
    let start: u64 = start.parse().ok()?;
    let end: u64 = end.parse().ok()?;
    let total: u64 = total.parse().ok()?;
    (start == 0 && total > 0 && end.checked_add(1) == Some(total)).then_some(total)
}

/// True when the HTTP response carries the full file: either `200 OK` without a
/// `Content-Range`, or `206 Partial Content` covering `bytes 0-(total-1)/total`.
pub(super) fn is_whole_response(response: &reqwest::Response) -> bool {
    let range = response.headers().get(reqwest::header::CONTENT_RANGE);
    match response.status() {
        reqwest::StatusCode::OK => range.is_none(),
        reqwest::StatusCode::PARTIAL_CONTENT => {
            range
                .and_then(|value| value.to_str().ok())
                .and_then(whole_content_range_total)
                .is_some_and(|total| response.content_length().is_none_or(|len| len == total))
        }
        _ => false,
    }
}

pub(super) fn response_length(response: &reqwest::Response) -> Option<u64> {
    response.content_length().or_else(|| {
        if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            return None;
        }
        response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)?
            .to_str()
            .ok()
            .and_then(whole_content_range_total)
    })
}

#[derive(Default)]
pub(crate) struct SourceLevel {
    key: Option<String>,
    fallback_key: Option<String>,
    info: Option<Info>,
    status: &'static str,
    eligible: bool,
    measurable: bool,
    strong_hit: bool,
    preview: bool,
    partial: bool,
}

impl SourceLevel {
    pub(super) fn new(key: Option<String>, info: Option<Info>, preview: bool) -> Self {
        if preview { return Self { status: "preview", preview: true, ..Self::default() }; }
        Self {
            key,
            info,
            status: if info.is_some() { "ready" } else { "pending" },
            eligible: true,
            measurable: true,
            ..Self::default()
        }
    }

    pub(super) fn with_fallback(mut self, fallback_key: Option<String>) -> Self {
        if !self.preview {
            self.fallback_key = fallback_key;
        }
        self
    }

    pub(super) fn partial() -> Self { Self { status: "unavailable", partial: true, ..Self::default() } }
}

struct Measure {
    token: u64,
    stream: Stream,
    key: Option<String>,
    fallback_key: Option<String>,
    seconds: f64,
    cancel: Arc<AtomicBool>,
}

struct ActiveGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = false;
        cvar.notify_all();
    }
}

/// Spawned lazily on the first complete track. One decoder, up to eight waiting streams;
/// full PCM is never retained, the audio thread never waits, and nothing is downloaded here.
fn analyzer(mut cache: Cache, jobs: UnboundedSender<Job>, active: Arc<(Mutex<bool>, Condvar)>) -> Option<SyncSender<Measure>> {
    let (tx, rx) = mpsc::sync_channel::<Measure>(8);
    std::thread::Builder::new().name("enji-loudness".into()).spawn(move || {
        for task in rx {
            if task.cancel.load(Ordering::Relaxed) { continue; }
            {
                let (lock, _) = &*active;
                *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            }
            // `_guard` is declared before `task` is consumed in the inner block so
            // `task.stream` (and any OS file handle) drops before waiters wake up.
            let _guard = ActiveGuard(active.clone());
            {
                let task = task;
                let key = task.key.or_else(|| loudness::content_key(&task.stream, &task.cancel));
                let info = key.as_deref().and_then(|key| {
                    let mut dirty = false;
                    let info = if let Some(info) = cache.get(key).filter(|info| info.source() == "measured") {
                        info
                    } else {
                        let info = loudness::measure(&task.stream, task.seconds, &task.cancel)?;
                        if task.cancel.load(Ordering::Relaxed) { return None; }
                        cache.insert(key.to_owned(), info);
                        dirty = true;
                        info
                    };
                    if let Some(fallback) = task.fallback_key.as_deref()
                        && cache.get(fallback) != Some(info)
                    {
                        cache.insert(fallback.to_owned(), info);
                        dirty = true;
                    }
                    if dirty && let Err(err) = cache.save() { eprintln!("loudness cache: {err}"); }
                    Some(info)
                });
                if !task.cancel.load(Ordering::Relaxed) {
                    let _ = jobs.send(Job::SourceMeasured {
                        token: task.token,
                        key,
                        fallback_key: task.fallback_key,
                        info,
                    });
                }
            }
        }
    }).ok()?;
    Some(tx)
}

const MAX_HINTS: usize = 512;
type Hints = VecDeque<(String, String, f32)>;

fn load_hints() -> Hints {
    let Ok(file) = fs::File::open(store::dir().join("plugin-gains.json")) else { return Hints::new() };
    let rows: Hints = serde_json::from_reader(file.take(256 * 1024)).unwrap_or_default();
    rows.into_iter().filter(|(scope, key, db)| scope.len() == 40 && key.len() <= 256 && (-24.0..=12.0).contains(db))
        .take(MAX_HINTS).collect()
}

/// One serial writer. A busy plugin can only replace the pending snapshot, not queue an
/// unbounded series of file writes. Audio callbacks never access this file.
fn hint_writer() -> watch::Sender<Hints> {
    let (tx, mut rx) = watch::channel(Hints::new());
    tokio::spawn(async move {
        while rx.changed().await.is_ok() {
            let entries = rx.borrow_and_update().clone();
            let _ = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                let dir = store::dir();
                fs::create_dir_all(&dir)?;
                let tmp = dir.join(format!("plugin-gains.{}.tmp", std::process::id()));
                let data = serde_json::to_vec(&entries)?;
                fs::write(&tmp, data)?;
                fs::rename(tmp, dir.join("plugin-gains.json"))
            }).await.map(|r| if let Err(err) = r { eprintln!("plugin gain cache: {err}"); });
        }
    });
    tx
}

pub(super) struct Normalization {
    current: Option<SourceLevel>,
    cache: Cache,
    analysis: Option<SyncSender<Measure>>,
    cancel: Arc<AtomicBool>,
    active: Arc<(Mutex<bool>, Condvar)>,
    /// Report the gain the output acknowledges, never the one we merely requested.
    actual: Option<(f32, bool)>,
    pub(super) scopes: HashMap<String, String>,
    hints: Hints,
    writer: Option<watch::Sender<Hints>>,
    dirty: bool,
    last_save: Option<Instant>,
}

impl Normalization {
    pub(super) fn load() -> Self {
        Self { current: None, cache: Cache::load(), analysis: None, cancel: Arc::new(AtomicBool::new(false)),
            active: Arc::new((Mutex::new(false), Condvar::new())),
            actual: None, scopes: HashMap::new(), hints: load_hints(), writer: None, dirty: false, last_save: None }
    }

    #[cfg(test)]
    pub(super) fn empty() -> Self {
        Self {
            current: None,
            cache: Cache::default(),
            analysis: None,
            cancel: Arc::new(AtomicBool::new(false)),
            active: Arc::new((Mutex::new(false), Condvar::new())),
            actual: None,
            scopes: HashMap::new(),
            hints: Hints::default(),
            writer: None,
            dirty: false,
            last_save: None,
        }
    }

    pub(super) fn reset_track(&mut self) { self.current = None; self.actual = None; }

    pub(super) fn prepare(&mut self, mut level: SourceLevel) {
        if level.partial {
            if let Some(current) = &mut self.current {
                if current.preview { return; }
                current.measurable = false;
                if current.strong_hit && current.info.is_some() {
                    return;
                }
                current.eligible = false;
                current.info = None;
                current.status = "unavailable";
                return;
            }
            self.current = Some(level);
            return;
        }
        if level.eligible {
            if let Some(info) = level.key.as_deref().and_then(|key| self.cache.get(key)) {
                level.info = Some(info);
                level.strong_hit = true;
                level.status = "ready";
            } else if let Some(info) = level.fallback_key.as_deref().and_then(|key| self.cache.get(key)) {
                level.info = Some(info);
                level.strong_hit = false;
                level.status = "ready";
            }
        }
        self.current = Some(level);
    }

    pub(super) fn cancel_measurements(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        if let Some(source) = self.current.as_mut().filter(|s| s.status == "measuring") {
            source.status = if source.info.is_some() { "ready" } else { "deferred" };
        }
    }

    /// Cancel any in-flight loudness analysis and wait until its OS file handle
    /// is closed (required before deleting a local audio file on Windows).
    pub(super) fn cancel_and_wait(&mut self) {
        self.cancel_measurements();
        let (lock, cvar) = &*self.active;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = cvar.wait_timeout_while(guard, Duration::from_secs(2), |busy| *busy);
    }

    pub(super) fn incomplete(&mut self) {
        if let Some(source) = &mut self.current {
            if source.preview { return; }
            source.measurable = false;
            if !(source.strong_hit && source.info.is_some()) {
                source.eligible = false;
                source.info = None;
                source.status = "unavailable";
            }
        }
    }

    pub(super) fn analyze(&mut self, token: u64, stream: Stream, seconds: f64, jobs: &UnboundedSender<Job>) {
        let Some(source) = &mut self.current else { return };
        let already_measured = source.strong_hit
            && source.info.is_some_and(|info| info.source() == "measured");
        if !source.eligible || !source.measurable || source.status == "measuring" || already_measured { return; }
        if self.analysis.is_none() { self.analysis = analyzer(self.cache.clone(), jobs.clone(), self.active.clone()); }
        let task = Measure {
            token,
            stream,
            key: source.key.clone(),
            fallback_key: source.fallback_key.clone(),
            seconds,
            cancel: self.cancel.clone(),
        };
        source.status = if self.analysis.as_ref().is_some_and(|tx| tx.try_send(task).is_ok()) {
            "measuring"
        } else if source.info.is_some() {
            "ready"
        } else {
            "deferred"
        };
    }

    pub(super) fn measured(&mut self, same_play: bool, key: Option<String>, fallback_key: Option<String>, info: Option<Info>) {
        if let Some(info) = info {
            if let Some(key) = &key { self.cache.insert(key.clone(), info); }
            if let Some(fallback) = &fallback_key { self.cache.insert(fallback.clone(), info); }
        }
        if let Some(source) = self.current.as_mut().filter(|_| same_play) {
            if key.is_some() {
                source.key = key;
                if info.is_some() { source.strong_hit = true; }
            }
            source.info = info.or(source.info);
            source.status = if source.info.is_some() { "ready" } else { "unavailable" };
        }
    }

    pub(super) fn gain_for_play(&self, enabled: bool, provider: &str) -> f32 {
        let Some(source) = self.current.as_ref().filter(|s| enabled && s.eligible) else { return 0.0 };
        let Some(info) = source.info else { return 0.0 };
        let hint = self.scopes.get(provider).zip(source.key.as_ref()).and_then(|(scope, key)| {
            self.hints.iter().find(|(owner, src, _)| owner == scope && src == key).map(|(_, _, db)| *db)
        });
        hint.map_or_else(|| info.playback_gain_db(), |db| info.limit_playback_gain_db(db))
    }

    /// Accept only a hint for the selected plugin and the exact advertised encode. This
    /// method intentionally has no access to Audio: a late result cannot alter this play.
    pub(super) fn suggest(&mut self, provider: &str, key: &str, db: f64) {
        let Some(scope) = self.scopes.get(provider) else { return };
        if !(-24.0..=12.0).contains(&db) || !self.current.as_ref().is_some_and(|s| s.eligible && s.key.as_deref() == Some(key)) { return; }
        if let Some(i) = self.hints.iter().position(|(owner, src, _)| owner == scope && src == key) {
            if self.hints[i].2 == db as f32 { return; }
            self.hints.remove(i);
        }
        self.hints.push_front((scope.clone(), key.to_owned(), db as f32));
        self.hints.truncate(MAX_HINTS);
        self.dirty = true;
    }

    pub(super) fn flush_hints(&mut self) {
        if self.dirty && self.last_save.is_none_or(|last| last.elapsed() >= Duration::from_secs(1)) {
            self.writer.get_or_insert_with(hint_writer).send_replace(self.hints.clone());
            self.dirty = false;
            self.last_save = Some(Instant::now());
        }
    }

    pub(super) fn acknowledged(&mut self, db: f32, bypass: bool) -> bool {
        if self.current.is_none() || self.actual == Some((db, bypass)) { return false; }
        self.actual = Some((db, bypass));
        true
    }

    pub(super) fn snapshot(&self, token: u64, enabled: bool, provider: &str) -> Value {
        let Some(s) = &self.current else { return Value::Null };
        json!({"playbackToken":token.to_string(), "sourceKey":s.key, "enabled":enabled,
            "provider":(!provider.is_empty()).then_some(provider), "status": if enabled { s.status } else { "disabled" },
            "source":s.info.map(|v| v.source()), "integratedLufs":s.info.and_then(|v| v.integrated_lufs()),
            "truePeakDbtp":s.info.and_then(|v| v.true_peak_dbtp()), "samplePeakDbfs":s.info.and_then(|v| v.sample_peak_dbfs()),
            "recommendedGainDb":s.info.map(|v| v.playback_gain_db()), "appliedGainDb":self.actual.map(|(db, _)| db),
            "bitPerfectBypass":self.actual.is_some_and(|(_, bypass)| bypass)})
    }
}

impl Drop for Normalization {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Relaxed); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_normalization() -> Normalization {
        Normalization {
            current: None,
            cache: Cache::default(),
            analysis: None,
            cancel: Arc::new(AtomicBool::new(false)),
            active: Arc::new((Mutex::new(false), Condvar::new())),
            actual: None,
            scopes: HashMap::new(),
            hints: Hints::new(),
            writer: None,
            dirty: false,
            last_save: None,
        }
    }

    fn measured(lufs: f32, sample_peak: f32, true_peak: Option<f32>) -> Info {
        Info::from_json(&json!({
            "source": "measured",
            "level": lufs,
            "sample_peak_dbfs": sample_peak,
            "true_peak_dbtp": true_peak,
        })).unwrap()
    }

    #[test]
    fn etag_key_excludes_signed_url_and_rejects_weak_validators() {
        let a = etag_key_from(42, "\"abc123\"", Some(1024)).unwrap();
        let b = etag_key_from(42, " \"abc123\" ", Some(1024)).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, etag_key_from(42, "\"abc123\"", Some(2048)).unwrap());
        assert_ne!(a, etag_key_from(42, "\"abc123\"", None).unwrap());
        assert!(etag_key_from(42, "W/\"abc123\"", Some(1024)).is_none());
        assert!(etag_key_from(42, "\"\"", Some(1024)).is_none());
        assert!(etag_key_from(0, "\"abc123\"", Some(1024)).is_none());
    }

    #[test]
    fn whole_content_range_only_accepts_complete_zero_based_ranges() {
        assert_eq!(whole_content_range_total("bytes 0-99/100"), Some(100));
        assert_eq!(whole_content_range_total("BYTES 0-0/1"), Some(1));
        assert_eq!(whole_content_range_total("bytes 0-49/100"), None);
        assert_eq!(whole_content_range_total("bytes 1-99/100"), None);
        assert_eq!(whole_content_range_total("bytes */100"), None);
        assert_eq!(whole_content_range_total("bytes 0-99/*"), None);
        assert_eq!(whole_content_range_total("bytes 0-0/0"), None);
        assert_eq!(whole_content_range_total("items 0-99/100"), None);
    }

    #[test]
    fn partial_response_preserves_verified_online_cache_and_blocks_measurement() {
        let mut norm = test_normalization();
        let (tx, rx) = mpsc::sync_channel::<Measure>(8);
        let (jobs_tx, _jobs_rx) = tokio::sync::mpsc::unbounded_channel::<Job>();
        norm.analysis = Some(tx);

        let info = measured(-21.0, -0.3, Some(-0.2));
        norm.cache.insert("netease-v1:strong".into(), info);
        norm.prepare(
            SourceLevel::new(Some("netease-v1:strong".into()), None, false)
                .with_fallback(Some("netease-meta-v1:fb".into())),
        );
        norm.prepare(SourceLevel::partial());
        assert!((norm.gain_for_play(true, "") - 3.0).abs() < 1e-5);
        norm.analyze(1, Stream::new(None), 180.0, &jobs_tx);
        assert!(rx.try_recv().is_err());

        // Preview stays preview even if a partial notification arrives.
        norm.prepare(SourceLevel::new(None, None, true));
        norm.prepare(SourceLevel::partial());
        assert_eq!(norm.snapshot(2, true, "")["status"], "preview");
        assert_eq!(norm.gain_for_play(true, ""), 0.0);

        // Fallback-only cache without a strong hit is cleared on partial transfer.
        norm.cache.insert("netease-meta-v1:only".into(), info);
        norm.prepare(SourceLevel::new(None, None, false).with_fallback(Some("netease-meta-v1:only".into())));
        assert!((norm.gain_for_play(true, "") - 3.0).abs() < 1e-5);
        norm.prepare(SourceLevel::partial());
        assert_eq!(norm.gain_for_play(true, ""), 0.0);
        assert_eq!(norm.snapshot(3, true, "")["status"], "unavailable");
    }

    #[test]
    fn fallback_cache_hits_before_play_and_still_verifies_strong_key_while_hires_skips_remeasure() {
        let mut norm = test_normalization();
        let (tx, rx) = mpsc::sync_channel::<Measure>(8);
        let (jobs_tx, _jobs_rx) = tokio::sync::mpsc::unbounded_channel::<Job>();
        norm.analysis = Some(tx);

        let old_info = measured(-20.0, -1.0, Some(-0.5));
        let new_info = measured(-14.0, -0.5, Some(-0.2));
        norm.measured(false, Some("bytes-v1:old".into()), Some("netease-meta-v1:meta".into()), Some(old_info));

        // Pre-play hits fallback_key immediately, but still schedules post-download strong-key check.
        norm.prepare(SourceLevel::new(None, None, false).with_fallback(Some("netease-meta-v1:meta".into())));
        assert!((norm.gain_for_play(true, "") - 2.0).abs() < 1e-5);
        norm.analyze(1, Stream::new(None), 180.0, &jobs_tx);
        assert!(rx.try_recv().is_ok());

        // Remastered bytes update both strong key and fallback_key.
        norm.measured(true, Some("bytes-v1:new".into()), Some("netease-meta-v1:meta".into()), Some(new_info));
        assert_eq!(norm.cache.get("bytes-v1:new"), Some(new_info));
        assert_eq!(norm.cache.get("netease-meta-v1:meta"), Some(new_info));

        // 192 kHz measured entry (true_peak_dbtp == None) cached under strong key must not re-measure.
        let hires = measured(-22.0, -3.0, None);
        norm.cache.insert("netease-v1:hires".into(), hires);
        norm.prepare(SourceLevel::new(Some("netease-v1:hires".into()), None, false));
        assert!((norm.gain_for_play(true, "") - 4.0).abs() < 1e-5);
        norm.analyze(2, Stream::new(None), 180.0, &jobs_tx);
        assert!(rx.try_recv().is_err());
    }
}
