//! Online songs kept on disk, so that playing one again does not download it
//! again.
//!
//! A kept song is a data file named `<id>-<level>-<nonce>.<type>` plus a small
//! JSON sidecar named `<id>-<level>.json`. The sidecar is written last and is
//! the only proof that a data file is complete: a lookup reads it, checks the
//! level, the kind and the size on disk, and only then plays the file. The
//! level is the one the service actually served, never the one asked for — a
//! request answered with a lower tier must not be kept as the requested one.
//! Only known levels with a matching extension are kept, so an unknown or
//! strange name from an answer can never become a file name.
//!
//! The signed CDN address expires and rotates, so it is never stored; the
//! sidecar keeps what the format line needs (`level`, `type`, `br`, `sr`) and
//! the size the data file must have. Downloads come into a fresh data file of
//! their own (the caller removes it unless `Pending::commit` runs after the
//! whole file arrived), so a cancelled, stalled or preview download never
//! becomes a kept song.
//!
//! Old entries are evicted by the data file's mtime, which is touched only
//! when a song is actually played, not when a cache lookup is merely checked.
//! Eviction and orphan cleanup run on a thread of their own: scanning a large
//! cache can take longer than a song's playback, so it must not run where the
//! player waits for its bytes. Nothing else in the cache folder is trusted:
//! only names that fit the safe pattern are ever removed or played.

use crate::{audio::Stream, store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// The service's levels this cache may keep a song under.
const LEVELS: &[&str] = &["standard", "higher", "exhigh", "lossless", "hires", "jyeffect", "jymaster", "sky", "vivid"];

/// How much disk kept songs may take in all. A single song bigger than a
/// quarter of it is streamed through a temporary file but never kept, so one
/// large file cannot push out many smaller ones; eviction leaves the cache
/// at three quarters, so the next songs do not scan it again for every keep.
const LIMIT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

static NONCE: AtomicU64 = AtomicU64::new(0);
static BUDGET: OnceLock<Mutex<Option<u64>>> = OnceLock::new();
static PRUNING: AtomicBool = AtomicBool::new(false);

fn budget() -> &'static Mutex<Option<u64>> {
    BUDGET.get_or_init(|| Mutex::new(None))
}

fn in_flight() -> &'static Mutex<HashSet<PathBuf>> {
    static ACTIVE: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

/// A song the service actually served, as the cache keys it.
pub(crate) struct Served {
    pub level: String,
    pub kind: String,
    pub br: i64,
    pub sr: i64,
    pub size: Option<u64>,
}

/// What the song address answer says is served, when it names a level and
/// kind this cache knows how to keep.
pub(crate) fn served(data: &Value) -> Option<Served> {
    let level = data["level"].as_str()?.trim().to_ascii_lowercase();
    let kind = data["type"].as_str()?.trim().to_ascii_lowercase();
    if !keepable(&level, &kind) {
        return None;
    }
    Some(Served {
        level,
        kind,
        br: data["br"].as_i64().unwrap_or(0),
        sr: data["sr"].as_i64().unwrap_or(0),
        size: data["size"].as_u64().filter(|&size| size > 0),
    })
}

/// Whether a song of `level` and file kind `kind` may be kept: a known level,
/// and an extension that matches it. Lossless levels are FLAC, lossy ones MP3,
/// and AV3A is only the vivid tier. Anything else is never used for a file
/// name: an unknown level is a file name too, not just a label.
pub(crate) fn keepable(level: &str, kind: &str) -> bool {
    LEVELS.contains(&level)
        && match kind {
            "mp3" => matches!(level, "standard" | "higher" | "exhigh"),
            "flac" => matches!(level, "lossless" | "hires" | "jyeffect" | "jymaster" | "sky"),
            "av3a" => level == "vivid",
            _ => false,
        }
}

/// A data file name made here is a single safe path component: letters, digits
/// and `-`, `.`, `_`, not a dot file and without `..`. A sidecar read from
/// disk is checked against this before its file is touched or played.
fn safe_data_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.starts_with('.')
        && !name.contains("..")
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
}

#[derive(Serialize, Deserialize)]
struct Meta {
    level: String,
    kind: String,
    br: i64,
    sr: i64,
    size: u64,
    file: String,
}

/// The persistent cache in `dir`.
pub(crate) struct Cache {
    dir: PathBuf,
    limit: u64,
}

impl Cache {
    pub(crate) fn new(dir: PathBuf, limit: u64) -> Self {
        Self { dir, limit }
    }

    /// The one cache of the app, in its data folder.
    pub(crate) fn global() -> &'static Self {
        static CACHE: OnceLock<Cache> = OnceLock::new();
        CACHE.get_or_init(|| Self::new(dir(), LIMIT_BYTES))
    }

    fn meta_path(&self, id: i64, level: &str) -> PathBuf {
        self.dir.join(format!("{id}-{level}.json"))
    }

    /// A kept song at the level and kind the service would serve now, if a
    /// complete one is on disk. A playback hit touches the file's mtime (the
    /// least recently played go first); a mere check does not.
    pub(crate) fn lookup(&self, id: i64, level: &str, kind: &str, expected: Option<u64>) -> Option<Stream> {
        if id <= 0 || !keepable(level, kind) {
            return None;
        }
        let meta: Meta = serde_json::from_slice(&fs::read(self.meta_path(id, level)).ok()?).ok()?;
        if meta.level != level || meta.kind != kind || !keepable(&meta.level, &meta.kind) {
            return None;
        }
        let prefix = format!("{id}-{level}-");
        if !safe_data_name(&meta.file) || !meta.file.starts_with(&prefix) || !meta.file.ends_with(&format!(".{kind}")) {
            return None;
        }
        let path = self.dir.join(&meta.file);
        let len = fs::metadata(&path).ok()?.len();
        if len == 0 || len != meta.size {
            return None;
        }
        if let Some(expected) = expected
            && expected != len
        {
            // The service now serves a file of another size: the old one is stale.
            return None;
        }
        if let Ok(file) = OpenOptions::new().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(Stream::from_local(path, len))
    }

    /// Start a fresh data file for a song the service served as `served`. The
    /// returned `Pending` removes the file unless it is committed once the
    /// download has finished.
    pub(crate) fn begin(&self, id: i64, served: &Served, total: Option<u64>) -> Option<(Stream, Pending)> {
        if id <= 0 || !keepable(&served.level, &served.kind) {
            return None;
        }
        let expected = served.size.or(total);
        if expected.is_some_and(|size| size > self.limit / 4) {
            return None;
        }
        fs::create_dir_all(&self.dir).ok()?;
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
        let name = format!("{id}-{}-{nanos:x}-{nonce}.{}", served.level, served.kind);
        let path = self.dir.join(&name);
        // Register the new file while it is created, so a prune running at
        // the same time never takes it for an orphan without a sidecar.
        let mut active = in_flight().lock().unwrap_or_else(|error| error.into_inner());
        let stream = Stream::new_at(path.clone(), total).ok()?;
        active.insert(path.clone());
        drop(active);
        let pending = Pending {
            meta_path: self.meta_path(id, &served.level),
            path,
            meta: Meta { level: served.level.clone(), kind: served.kind.clone(), br: served.br, sr: served.sr, size: 0, file: name },
            expected,
            committed: false,
        };
        Some((stream, pending))
    }

    /// Remove leftovers without a sidecar, entries that no longer match what
    /// they say, and — when over `limit` — the least recently played until
    /// the cache is back at three quarters of the limit. Returns the bytes left.
    pub(crate) fn prune(&self) -> u64 {
        let active: HashSet<PathBuf> = in_flight().lock().unwrap_or_else(|error| error.into_inner()).clone();
        let Ok(entries) = fs::read_dir(&self.dir) else { return 0 };
        type NamedPath = (PathBuf, String);
        let (mut sidecars, mut data): (Vec<NamedPath>, Vec<NamedPath>) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if path.is_dir() {
                continue;
            }
            if name.ends_with(".json") {
                sidecars.push((path, name));
            } else {
                data.push((path, name));
            }
        }
        let mut kept: Vec<(PathBuf, PathBuf, u64, SystemTime)> = Vec::new();
        let mut referenced: HashSet<String> = HashSet::new();
        for (meta_path, name) in sidecars {
            let stem = name.trim_end_matches(".json");
            let Some((id, level)) = stem.split_once('-') else {
                let _ = fs::remove_file(&meta_path);
                continue;
            };
            let Ok(id) = id.parse::<i64>() else {
                let _ = fs::remove_file(&meta_path);
                continue;
            };
            let valid = (|| -> Option<(PathBuf, u64, SystemTime)> {
                let meta: Meta = serde_json::from_slice(&fs::read(&meta_path).ok()?).ok()?;
                if meta.level != level || !keepable(&meta.level, &meta.kind) || !safe_data_name(&meta.file) {
                    return None;
                }
                if !meta.file.starts_with(&format!("{id}-{level}-")) || !meta.file.ends_with(&format!(".{}", meta.kind)) {
                    return None;
                }
                let path = self.dir.join(&meta.file);
                let file = fs::metadata(&path).ok()?;
                if file.len() == 0 || file.len() != meta.size {
                    return None;
                }
                Some((path, meta.size, file.modified().unwrap_or(UNIX_EPOCH)))
            })();
            match valid {
                Some((data_path, size, modified)) => {
                    referenced.insert(data_path.file_name().and_then(|name| name.to_str()).unwrap_or("").to_string());
                    kept.push((meta_path, data_path, size, modified));
                }
                None => {
                    let _ = fs::remove_file(&meta_path);
                }
            }
        }
        let now = SystemTime::now();
        for (path, name) in data {
            if active.contains(&path) || referenced.contains(&name) {
                continue;
            }
            // A sidecar being written right now shares its `.tmp` ending with
            // these; leave anything very recent alone and let a later prune
            // take what never became an entry.
            let fresh_tmp = name.ends_with(".tmp") && fs::metadata(&path).and_then(|meta| meta.modified()).is_ok_and(|modified| now.duration_since(modified).is_ok_and(|age| age.as_secs() < 3600));
            if !fresh_tmp {
                let _ = fs::remove_file(&path);
            }
        }
        let mut total: u64 = kept.iter().map(|(_, _, size, _)| *size).sum();
        if total > self.limit {
            let target = self.limit / 4 * 3;
            kept.sort_by_key(|(_, _, _, modified)| *modified);
            for (meta_path, data_path, size, _) in kept {
                if total <= target {
                    break;
                }
                // The sidecar goes first, so a reader stops seeing the entry;
                // a data file another handle still holds (Windows) is left for
                // the orphan pass above next time.
                if fs::remove_file(&meta_path).is_ok() && fs::remove_file(&data_path).is_ok() {
                    total = total.saturating_sub(size);
                }
            }
        }
        total
    }
}

/// A download headed for the cache: holds the data file path and the sidecar
/// to write when it is complete. Dropped incomplete, the data file is removed.
pub(crate) struct Pending {
    meta_path: PathBuf,
    path: PathBuf,
    meta: Meta,
    expected: Option<u64>,
    committed: bool,
}

impl Pending {
    /// Keep the fully downloaded song: write the sidecar last, so a reader
    /// never takes a partial file for a kept one. Returns the bytes kept.
    pub(crate) fn commit(mut self) -> Option<u64> {
        let len = fs::metadata(&self.path).ok()?.len();
        if len == 0 || self.expected.is_some_and(|expected| expected != len) {
            return None;
        }
        self.meta.size = len;
        write_sidecar(&self.meta_path, &serde_json::to_vec(&self.meta).ok()?).ok()?;
        self.committed = true;
        self.unregister();
        request_prune(len);
        Some(len)
    }

    fn unregister(&self) {
        in_flight().lock().unwrap_or_else(|error| error.into_inner()).remove(&self.path);
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        self.unregister();
        let _ = fs::remove_file(&self.path);
    }
}

/// The cache in the app's data folder.
fn dir() -> PathBuf {
    store::dir().join("song-cache")
}

/// Write bytes to `path` through a temporary file in the same folder, so a
/// reader sees the old contents or the new ones, never half of either. A
/// rename over an existing file another handle holds open fails on Windows,
/// where the old file is replaced instead.
fn write_sidecar(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("entry");
    let tmp = path.with_file_name(format!("{name}.{}-{nonce}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.flush()) {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    drop(file);
    if fs::rename(&tmp, path).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(path);
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(error)
        }
    }
}

/// Whether a newly kept song (of `len` bytes) calls for a prune, and if so
/// starts one on a thread of its own. The known total is kept in memory, so
/// keeping a song costs no directory scan until the limit is crossed; the
/// first keep after a launch measures what is already on disk.
fn request_prune(len: u64) {
    let over = {
        let mut budget = budget().lock().unwrap_or_else(|error| error.into_inner());
        match *budget {
            Some(total) => {
                let total = total.saturating_add(len);
                *budget = Some(total);
                total > LIMIT_BYTES
            }
            None => true,
        }
    };
    if over {
        spawn_prune();
    }
}

fn spawn_prune() {
    if PRUNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("enji-song-cache".into()).spawn(|| {
        let total = Cache::global().prune();
        *budget().lock().unwrap_or_else(|error| error.into_inner()) = Some(total);
        PRUNING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        PRUNING.store(false, Ordering::Release);
    }
}

/// Called once when the engine starts: remove data files a previous run left
/// without a sidecar, and measure the cache (trimming it if it is over the
/// limit from a previous session) without holding up startup.
pub(crate) fn cleanup_at_startup() {
    *budget().lock().unwrap_or_else(|error| error.into_inner()) = None;
    spawn_prune();
}

#[cfg(test)]
mod tests {
    use super::{Cache, keepable, safe_data_name, served};
    use crate::audio::Stream;
    use serde_json::json;
    use std::{
        fs,
        io::Read,
        path::PathBuf,
        time::{Duration, SystemTime},
    };

    fn temp_cache(limit: u64) -> (Cache, PathBuf) {
        let dir = std::env::temp_dir().join(format!("enji-song-cache-{:032x}", rand::random::<u128>()));
        (Cache::new(dir.clone(), limit), dir)
    }

    fn keep(cache: &Cache, id: i64, level: &str, kind: &str, size: Option<u64>, body: &[u8]) -> bool {
        let served = super::Served { level: level.into(), kind: kind.into(), br: 1000, sr: 44100, size };
        let Some((stream, pending)) = cache.begin(id, &served, size) else { return false };
        stream.push(body);
        stream.finish();
        stream.is_complete() && pending.commit().is_some()
    }

    fn read_all(stream: &Stream) -> Vec<u8> {
        let mut reader = stream.open_complete().unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn only_known_levels_with_matching_extensions_are_kept() {
        assert!(keepable("standard", "mp3"));
        assert!(keepable("exhigh", "mp3"));
        assert!(keepable("lossless", "flac"));
        assert!(keepable("hires", "flac"));
        assert!(keepable("jyeffect", "flac"));
        assert!(keepable("jymaster", "flac"));
        assert!(keepable("sky", "flac"));
        assert!(keepable("vivid", "av3a"));
        // A mislabeled or unknown answer never becomes a cache entry.
        assert!(!keepable("hires", "mp3"));
        assert!(!keepable("lossless", "mp3"));
        assert!(!keepable("exhigh", "flac"));
        assert!(!keepable("sky", "mp3"));
        assert!(!keepable("vivid", "flac"));
        assert!(!keepable("unknown", "flac"));
        assert!(!keepable("../x", "flac"));
        assert!(!keepable("standard", "../mp3"));
    }

    #[test]
    fn file_names_from_an_answer_are_never_paths() {
        assert!(safe_data_name("42-hires-19a-0.flac"));
        for bad in ["", ".hidden", "a/b.flac", "a\\b.flac", "..", "a..b", "../42.flac", "/abs.flac", "42 hires.flac"] {
            assert!(!safe_data_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn served_takes_the_answer_and_rejects_unknown_answers() {
        let data = json!({"level": "hires", "type": "FLAC", "br": 1027934, "sr": 44100, "size": 29938580});
        let answer = served(&data).unwrap();
        assert_eq!((answer.level.as_str(), answer.kind.as_str(), answer.size), ("hires", "flac", Some(29938580)));
        // An echoed level with a lossy type is not a lossless answer.
        assert!(served(&json!({"level": "hires", "type": "mp3", "br": 320000, "sr": 44100})).is_none());
        assert!(served(&json!({"level": "", "type": "flac"})).is_none());
    }

    #[test]
    fn a_committed_song_is_looked_up_and_read_back() {
        let (cache, dir) = temp_cache(1 << 20);
        let body = b"kept flac bytes";
        assert!(keep(&cache, 42, "hires", "flac", Some(body.len() as u64), body));
        let stream = cache.lookup(42, "hires", "flac", Some(body.len() as u64)).unwrap();
        assert_eq!(read_all(&stream), body);
        // Another level, kind or expected size is not this entry.
        assert!(cache.lookup(42, "lossless", "flac", Some(body.len() as u64)).is_none());
        assert!(cache.lookup(42, "hires", "mp3", Some(body.len() as u64)).is_none());
        assert!(cache.lookup(42, "hires", "flac", Some(body.len() as u64 + 1)).is_none());
        assert!(cache.lookup(43, "hires", "flac", None).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_incomplete_or_mismatched_download_is_never_kept() {
        let (cache, dir) = temp_cache(1 << 20);
        let served = super::Served { level: "lossless".into(), kind: "flac".into(), br: 0, sr: 44100, size: Some(10) };
        // The stream fails its promised length: commit must refuse and the file goes.
        let (stream, pending) = cache.begin(7, &served, Some(10)).unwrap();
        stream.push(b"short");
        stream.finish();
        assert!(!stream.is_complete());
        assert!(pending.commit().is_none());
        assert!(cache.lookup(7, "lossless", "flac", None).is_none());

        // Dropping an unfinished download removes its data file too.
        let (stream, pending) = cache.begin(8, &served, Some(10)).unwrap();
        let path = pending.path.clone();
        stream.push(b"abc");
        drop(pending);
        assert!(!path.exists());

        // A file whose size no longer matches its sidecar is not served.
        assert!(keep(&cache, 9, "lossless", "flac", Some(4), b"data"));
        let meta_path = cache.meta_path(9, "lossless");
        let data_path = dir.join(fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().to_string()).find(|name| name.starts_with("9-lossless-")).unwrap());
        fs::write(&data_path, b"data grew").unwrap();
        assert!(cache.lookup(9, "lossless", "flac", None).is_none());
        assert!(meta_path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_drops_orphans_and_the_least_recently_played() {
        let (cache, dir) = temp_cache(40);
        let body = b"1234567890";
        for id in 1..=5 {
            assert!(keep(&cache, id, "standard", "mp3", Some(10), body));
        }
        // Make 1 the oldest and 5 the newest by the data file's mtime.
        let data_of = |id: i64| -> PathBuf {
            fs::read_dir(&dir)
                .unwrap()
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "mp3"))
                .find(|path| path.file_name().unwrap().to_string_lossy().starts_with(&format!("{id}-")))
                .unwrap()
        };
        let now = SystemTime::now();
        for id in 1..=5 {
            let _ = fs::OpenOptions::new().write(true).open(data_of(id)).unwrap().set_modified(now - Duration::from_secs((6 - id) as u64 * 10));
        }
        // An orphan data file and an invalid sidecar are cleaned up.
        let orphan = dir.join("99-standard-orphan.mp3");
        fs::write(&orphan, b"junk").unwrap();
        fs::write(cache.meta_path(6, "standard"), b"not json").unwrap();
        let total = cache.prune();
        // 50 bytes over a 40 byte limit: the two oldest go, leaving 30.
        assert_eq!(total, 30);
        assert!(cache.lookup(1, "standard", "mp3", None).is_none());
        assert!(cache.lookup(2, "standard", "mp3", None).is_none());
        for id in 3..=5 {
            assert!(cache.lookup(id, "standard", "mp3", None).is_some(), "{id}");
        }
        assert!(!orphan.exists());
        assert!(!cache.meta_path(6, "standard").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_lookup_touches_mtime_only_when_played() {
        let (cache, dir) = temp_cache(1 << 20);
        assert!(keep(&cache, 4, "standard", "mp3", Some(5), b"12345"));
        let data = fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|entry| entry.path()).find(|path| path.extension().is_some_and(|ext| ext == "mp3")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(600);
        fs::OpenOptions::new().write(true).open(&data).unwrap().set_modified(old).unwrap();
        assert_eq!(fs::metadata(&data).unwrap().modified().unwrap(), old);
        // The lookup is a playback of the song: it marks the file as used.
        let _stream = cache.lookup(4, "standard", "mp3", None).unwrap();
        assert!(fs::metadata(&data).unwrap().modified().unwrap() > old);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_song_bigger_than_a_quarter_of_the_cache_is_not_kept() {
        let (cache, dir) = temp_cache(100);
        let served = super::Served { level: "hires".into(), kind: "flac".into(), br: 0, sr: 96000, size: Some(26) };
        assert!(cache.begin(1, &served, Some(26)).is_none());
        let ok = super::Served { level: "hires".into(), kind: "flac".into(), br: 0, sr: 96000, size: Some(25) };
        assert!(cache.begin(2, &ok, Some(25)).is_some());
        let _ = fs::remove_dir_all(dir);
    }
}
