//! The files Enji keeps on this device, in the app's own folder: what the
//! core and the modules share of them.
//!
//! State JSON writes go through a single coalescing background writer thread
//! using atomic `tmp + rename`, keeping event loops non-blocking while
//! preserving causal write order across files (e.g. `queue.json` before
//! `place.json`).

use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// Where Enji keeps its files: the app's own storage on phones, watches and
/// TVs, the system's place for application data elsewhere (Application
/// Support, AppData, ~/.local/share).
pub fn dir() -> PathBuf {
    #[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "watchos"))]
    {
        bern::storage::data_dir().unwrap_or_else(std::env::temp_dir)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "watchos")))]
    {
        dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Enji")
    }
}

/// Where Enji keeps rebuildable caches: the platform's cache folder on every
/// system (`Library/Caches` on Apple, `cacheDir` on Android, `AppData/Local`
/// on Windows, `~/.cache` on Linux), falling back to [`dir`] when unavailable.
pub fn cache_dir() -> PathBuf {
    #[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "watchos"))]
    {
        bern::storage::cache_dir().unwrap_or_else(dir)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "watchos")))]
    {
        dirs::cache_dir().map(|base| base.join("Enji")).unwrap_or_else(dir)
    }
}

enum WritePayload {
    Json(serde_json::Value),
    Bytes(Vec<u8>),
}

impl WritePayload {
    fn into_bytes(self) -> Vec<u8> {
        match self {
            WritePayload::Json(value) => value.to_string().into_bytes(),
            WritePayload::Bytes(bytes) => bytes,
        }
    }

    fn as_json(&self) -> Option<serde_json::Value> {
        match self {
            WritePayload::Json(value) => Some(value.clone()),
            WritePayload::Bytes(bytes) => serde_json::from_slice(bytes).ok(),
        }
    }
}

#[derive(Default)]
struct PendingWrites {
    /// Causal FIFO order of distinct destination paths. Updating a path that is
    /// already queued moves it to the back so earlier writes to other files
    /// still land first while rapid updates to the same file coalesce.
    order: VecDeque<PathBuf>,
    payloads: HashMap<PathBuf, WritePayload>,
    writing: Option<PathBuf>,
}

struct AsyncWriter {
    state: std::sync::Arc<(Mutex<PendingWrites>, Condvar)>,
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("store");
    let tmp = path.with_file_name(format!("{file_name}.{}.{seq}.tmp", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.flush()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_res
}

static WRITER: OnceLock<AsyncWriter> = OnceLock::new();

impl AsyncWriter {
    fn try_global() -> Option<&'static Self> {
        WRITER.get()
    }

    fn global() -> &'static Self {
        WRITER.get_or_init(|| {
            let state = std::sync::Arc::new((Mutex::new(PendingWrites::default()), Condvar::new()));
            let bg = state.clone();
            let _ = std::thread::Builder::new()
                .name("enji-store-writer".into())
                .spawn(move || {
                    let (lock, cvar) = &*bg;
                    loop {
                        let (path, payload) = {
                            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                            loop {
                                if let Some(path) = guard.order.pop_front()
                                    && let Some(payload) = guard.payloads.remove(&path)
                                {
                                    guard.writing = Some(path.clone());
                                    break (path, payload);
                                }
                                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
                            }
                        };
                        let bytes = payload.into_bytes();
                        let _ = write_atomic(&path, &bytes);
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        guard.writing = None;
                        cvar.notify_all();
                    }
                });
            AsyncWriter { state }
        })
    }

    fn enqueue(&self, path: PathBuf, payload: WritePayload) {
        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.payloads.contains_key(&path)
            && let Some(pos) = guard.order.iter().position(|p| p == &path)
        {
            guard.order.remove(pos);
        }
        guard.order.push_back(path.clone());
        guard.payloads.insert(path, payload);
        cvar.notify_all();
    }

    /// Return a pending queued JSON value for `path` if one has not yet been
    /// popped by the writer; if `path` is currently in flight, wait briefly for
    /// the atomic rename to finish so readers always observe the latest state.
    fn pending_or_wait(&self, path: &Path) -> Option<serde_json::Value> {
        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(payload) = guard.payloads.get(path) {
            return payload.as_json();
        }
        while guard.writing.as_deref() == Some(path) {
            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            if let Some(payload) = guard.payloads.get(path) {
                return payload.as_json();
            }
        }
        None
    }

    fn flush(&self) {
        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !guard.order.is_empty() || guard.writing.is_some() {
            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}

pub fn cookie_path() -> PathBuf {
    dir().join("cookie.txt")
}

pub fn cookie() -> Option<String> {
    let text = fs::read_to_string(cookie_path()).ok()?;
    let text = text.trim();
    text.contains("MUSIC_U=").then(|| text.to_string())
}

/// Return a queued-but-not-yet-flushed JSON value for `name` (waiting if the
/// file is mid-write), or `None` when the on-disk file is already up to date.
/// Allows callers with typed `Deserialize` structs to stream directly from
/// disk without building an intermediate `serde_json::Value` DOM tree.
pub fn pending(name: &str) -> Option<serde_json::Value> {
    let path = dir().join(name);
    AsyncWriter::try_global()?.pending_or_wait(&path)
}

/// The JSON kept in `name`; `Null` when there is none.
pub fn read(name: &str) -> serde_json::Value {
    let path = dir().join(name);
    if let Some(writer) = AsyncWriter::try_global()
        && let Some(pending) = writer.pending_or_wait(&path)
    {
        return pending;
    }
    fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// Keep `value` as JSON in `name` via the non-blocking serial background writer.
pub fn write(name: &str, value: &serde_json::Value) {
    AsyncWriter::global().enqueue(dir().join(name), WritePayload::Json(value.clone()));
}

/// Keep raw pre-serialized bytes in `name` via the non-blocking serial background writer.
pub fn write_bytes(name: &str, bytes: Vec<u8>) {
    AsyncWriter::global().enqueue(dir().join(name), WritePayload::Bytes(bytes));
}

/// Wait until all queued background persistence writes have landed on disk.
pub fn flush() {
    if let Some(writer) = AsyncWriter::try_global() {
        writer.flush();
    }
}

fn plays_path() -> PathBuf {
    dir().join("plays.json")
}

/// How many times each song was played here, by song id.
pub fn plays() -> std::collections::HashMap<i64, i64> {
    let path = plays_path();
    let value = if let Some(writer) = AsyncWriter::try_global()
        && let Some(pending) = writer.pending_or_wait(&path)
    {
        pending
    } else {
        fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .unwrap_or(serde_json::Value::Null)
    };
    value
        .as_object()
        .map(|kept| {
            kept.iter()
                .filter_map(|(id, count)| Some((id.parse().ok()?, count.as_i64()?)))
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_plays(plays: &std::collections::HashMap<i64, i64>) {
    let mut map = serde_json::Map::with_capacity(plays.len());
    for (id, count) in plays {
        map.insert(id.to_string(), serde_json::Value::from(*count));
    }
    AsyncWriter::global().enqueue(plays_path(), WritePayload::Json(serde_json::Value::Object(map)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn async_writer_coalesces_writes_and_preserves_causal_order() {
        let root = std::env::temp_dir().join(format!(
            "enji-store-test-{}-{}",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let a = root.join("a.json");
        let b = root.join("b.json");

        let writer = AsyncWriter::global();
        for i in 0..20 {
            writer.enqueue(a.clone(), WritePayload::Json(json!({ "v": i })));
        }
        writer.enqueue(b.clone(), WritePayload::Json(json!({ "b": "done" })));
        writer.flush();

        let got_a: serde_json::Value = serde_json::from_str(&fs::read_to_string(&a).unwrap()).unwrap();
        let got_b: serde_json::Value = serde_json::from_str(&fs::read_to_string(&b).unwrap()).unwrap();
        assert_eq!(got_a["v"], 19);
        assert_eq!(got_b["b"], "done");
        let _ = fs::remove_dir_all(root);
    }
}
