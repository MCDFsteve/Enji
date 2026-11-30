//! Playlist loading helpers: persistent disk cache with LRU pruning,
//! `trackIds` pre-sorting and incremental diffing, and sliding-window
//! concurrent `song_detail` fetching with per-batch timeout and retry.

use crate::store;
use bern::media::MediaSource;
use enji_kit::convert;
use enji_protocol::enji::{Song, SongOrder};
use ncm_api_rs::{ApiClient, CryptoType, Query, RequestOption};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};
use tokio::task::JoinSet;

/// Number of tracks fetched first so a large playlist opens immediately.
pub(super) const FIRST_SCREEN: usize = 80;
/// Tracks per `song_detail` request after the first screen.
pub(super) const PAGE: usize = 250;
/// Maximum concurrent `song_detail` requests in the sliding window.
pub(super) const CONCURRENCY: usize = 5;

const CACHE_VERSION: u64 = 1;
const MAX_CACHED_PLAYLISTS: usize = 40;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const OUTLINE_RETRIES: [Duration; 1] = [Duration::from_millis(400)];
const BATCH_RETRIES: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(800)];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// A playlist snapshot kept in memory and on disk, always stored in canonical
/// playlist order (`place` ascending).
#[derive(Clone)]
pub(crate) struct CachedPlaylist {
    /// When NetEase says the playlist's tracks last changed (`trackUpdateTime`).
    /// `0` means stale/unknown and forces a `trackIds` diff on next open.
    pub changed: i64,
    pub info: Value,
    pub songs: Vec<Song>,
}

/// One entry in NetEase's `playlist.trackIds` array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrackEntry {
    pub id: i64,
    pub added: i64,
    pub place: i64,
}

/// Retain only the metadata fields needed to render the playlist header and
/// verify `trackUpdateTime`, dropping bulky `trackIds` / `tracks` arrays.
pub(super) fn slim_info(info: &Value) -> Value {
    let creator = &info["creator"];
    json!({
        "id": info["id"],
        "name": info["name"],
        "coverImgUrl": info["coverImgUrl"],
        "picUrl": info["picUrl"],
        "trackCount": info["trackCount"],
        "playCount": info["playCount"],
        "description": info["description"],
        "specialType": info["specialType"],
        "trackUpdateTime": info["trackUpdateTime"],
        "creator": {
            "userId": creator["userId"],
            "nickname": creator["nickname"],
            "avatarUrl": creator["avatarUrl"],
        },
    })
}

/// Extract ordered `(id, at, place)` entries from `outline()` response JSON.
pub(super) fn parse_track_ids(info: &Value) -> Vec<TrackEntry> {
    info["trackIds"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .filter_map(|one| Some((one["id"].as_i64()?, one["at"].as_i64().unwrap_or(0))))
                .enumerate()
                .map(|(place, (id, added))| TrackEntry {
                    id,
                    added,
                    place: place as i64,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Order `tracks` before fetching when the target sort key is already known
/// (`Default`, `Added`, `Plays`). For `Name` / `Artist`, stream in default
/// order first and sort once all songs arrive to prevent the list from jumping.
pub(super) fn plan_tracks(
    tracks: &[TrackEntry],
    order: &SongOrder,
    reversed: bool,
) -> (Vec<TrackEntry>, bool) {
    match order {
        SongOrder::Default => {
            let mut planned = tracks.to_vec();
            if reversed {
                planned.reverse();
            }
            (planned, true)
        }
        SongOrder::Added => {
            let mut planned = tracks.to_vec();
            planned.sort_by(|a, b| b.added.cmp(&a.added).then(a.place.cmp(&b.place)));
            if reversed {
                planned.reverse();
            }
            (planned, true)
        }
        SongOrder::Plays => {
            let plays = plays_for_tracks(tracks);
            let mut indexed: Vec<(TrackEntry, i64)> = tracks.iter().copied().zip(plays).collect();
            indexed.sort_by(|(a, ap), (b, bp)| bp.cmp(ap).then(a.place.cmp(&b.place)));
            if reversed {
                indexed.reverse();
            }
            (indexed.into_iter().map(|(entry, _)| entry).collect(), true)
        }
        SongOrder::Name | SongOrder::Artist => (tracks.to_vec(), false),
    }
}

fn plays_for_tracks(tracks: &[TrackEntry]) -> Vec<i64> {
    let mut probes: Vec<Song> = tracks
        .iter()
        .map(|entry| Song {
            id: entry.id,
            index: 0,
            rank: 0,
            name: String::new(),
            artists: String::new(),
            album: String::new(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 0.0,
            duration: String::new(),
            unavailable: false,
            album_id: 0,
            artist_id: 0,
            file: String::new(),
            plays: 0,
            added: 0,
            place: 0,
            downloaded: false,
        })
        .collect();
    enji_kit::plays::dress(&mut probes);
    probes.into_iter().map(|song| song.plays).collect()
}

/// Fetch playlist metadata and `trackIds` with timeout and short retry.
pub(super) async fn fetch_outline(client: &ApiClient, id: i64) -> Result<Value, String> {
    let body = json!({ "id": id.to_string(), "n": 0, "s": 8 });
    let mut last_err = String::new();
    for attempt in 0..=OUTLINE_RETRIES.len() {
        let option = RequestOption {
            crypto: CryptoType::Eapi,
            ..Default::default()
        };
        match tokio::time::timeout(
            REQUEST_TIMEOUT,
            client.request("/api/v6/playlist/detail", body.clone(), option),
        )
        .await
        {
            Ok(Ok(r)) => {
                let playlist = r.body["playlist"].clone();
                if playlist.is_object() {
                    return Ok(playlist);
                }
                last_err = "歌单数据无效".to_string();
            }
            Ok(Err(e)) => last_err = e.to_string(),
            Err(_) => last_err = "请求超时".to_string(),
        }
        if let Some(wait) = OUTLINE_RETRIES.get(attempt) {
            tokio::time::sleep(*wait).await;
        }
    }
    Err(last_err)
}

/// Fetch one batch of `song_detail` entries with timeout and short backoff retry.
pub(super) async fn fetch_batch(
    client: &ApiClient,
    entries: &[TrackEntry],
) -> Result<Vec<Song>, String> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let mut seen = HashSet::with_capacity(entries.len());
    let mut asked = String::with_capacity(entries.len() * 11);
    for entry in entries {
        if seen.insert(entry.id) {
            if !asked.is_empty() {
                asked.push(',');
            }
            asked.push_str(&entry.id.to_string());
        }
    }

    let mut last_err = String::new();
    for attempt in 0..=BATCH_RETRIES.len() {
        let query = Query::new().param("ids", &asked);
        match tokio::time::timeout(REQUEST_TIMEOUT, client.song_detail(&query)).await {
            Ok(Ok(r)) => {
                let mut found: HashMap<i64, &Value> = HashMap::new();
                for one in r.body["songs"].as_array().into_iter().flatten() {
                    if let Some(id) = one["id"].as_i64() {
                        found.insert(id, one);
                    }
                }
                let mut privileges: HashMap<i64, &Value> = HashMap::new();
                for one in r.body["privileges"].as_array().into_iter().flatten() {
                    if let Some(id) = one["id"].as_i64() {
                        privileges.insert(id, one);
                    }
                }
                let mut songs: Vec<Song> = entries
                    .iter()
                    .filter_map(|entry| {
                        let one = found.get(&entry.id)?;
                        let privilege = privileges.get(&entry.id).copied();
                        let place = entry.place.max(0) as usize;
                        Some(Song {
                            added: entry.added,
                            place: entry.place,
                            ..convert::song(one, place, privilege)
                        })
                    })
                    .collect();
                enji_kit::dress_all(&mut songs);
                return Ok(songs);
            }
            Ok(Err(e)) => last_err = e.to_string(),
            Err(_) => last_err = "请求超时".to_string(),
        }
        if let Some(wait) = BATCH_RETRIES.get(attempt) {
            tokio::time::sleep(*wait).await;
        }
    }
    Err(last_err)
}

/// Fetch only the missing `TrackEntry` items via a sliding-window concurrent
/// pool. Returns the fetched songs keyed by id and whether every batch
/// succeeded cleanly.
pub(super) async fn fetch_missing_map(
    client: &ApiClient,
    missing: &[TrackEntry],
) -> (HashMap<i64, Song>, bool) {
    let mut unique = Vec::with_capacity(missing.len());
    let mut seen = HashSet::with_capacity(missing.len());
    for &entry in missing {
        if seen.insert(entry.id) {
            unique.push(entry);
        }
    }
    if unique.is_empty() {
        return (HashMap::new(), true);
    }

    let chunks: Vec<Vec<TrackEntry>> = unique.chunks(PAGE).map(|chunk| chunk.to_vec()).collect();
    let mut next_spawn = 0usize;
    let mut set: JoinSet<Result<Vec<Song>, String>> = JoinSet::new();
    let mut fetched = HashMap::with_capacity(unique.len());
    let mut all_ok = true;

    while next_spawn < chunks.len() && set.len() < CONCURRENCY {
        let client = client.clone();
        let chunk = chunks[next_spawn].clone();
        next_spawn += 1;
        set.spawn(async move { fetch_batch(&client, &chunk).await });
    }

    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(Ok(songs)) => {
                for song in songs {
                    fetched.insert(song.id, song);
                }
            }
            _ => all_ok = false,
        }
        if next_spawn < chunks.len() {
            let client = client.clone();
            let chunk = chunks[next_spawn].clone();
            next_spawn += 1;
            set.spawn(async move { fetch_batch(&client, &chunk).await });
        }
    }

    (fetched, all_ok)
}

/// Assemble the canonical song list for `tracks` from `pool`, updating each
/// track's `added` timestamp, canonical `place`, and dynamic local/play dress.
pub(super) fn assemble_diff(tracks: &[TrackEntry], pool: &HashMap<i64, Song>) -> Vec<Song> {
    let mut songs: Vec<Song> = tracks
        .iter()
        .filter_map(|entry| {
            let mut song = pool.get(&entry.id)?.clone();
            song.added = entry.added;
            song.place = entry.place;
            Some(song)
        })
        .enumerate()
        .map(|(i, song)| Song {
            index: i as i64,
            rank: i as i64 + 1,
            ..song
        })
        .collect();
    enji_kit::dress_all(&mut songs);
    songs
}

// MARK: Disk cache

fn cache_dir() -> PathBuf {
    store::dir().join("playlists")
}

fn cache_path(uid: i64, id: i64) -> PathBuf {
    cache_dir().join(format!("{uid}-{id}.json"))
}

fn song_to_cache_json(song: &Song) -> Value {
    json!({
        "id": song.id,
        "name": song.name,
        "artists": song.artists,
        "album": song.album,
        "cover": song.cover.url,
        "artwork": song.artwork.url,
        "seconds": song.seconds,
        "unavailable": song.unavailable,
        "album_id": song.album_id,
        "artist_id": song.artist_id,
        "added": song.added,
        "place": song.place,
    })
}

fn song_from_cache_json(value: &Value, index: usize) -> Option<Song> {
    let id = value["id"].as_i64().filter(|&id| id != 0)?;
    let text = |key: &str| value[key].as_str().unwrap_or("").to_string();
    let seconds = value["seconds"].as_f64().unwrap_or(0.0);
    Some(Song {
        id,
        index: index as i64,
        rank: index as i64 + 1,
        name: text("name"),
        artists: text("artists"),
        album: text("album"),
        cover: MediaSource::new(text("cover")),
        artwork: MediaSource::new(text("artwork")),
        seconds,
        duration: convert::clock(seconds),
        unavailable: value["unavailable"].as_bool().unwrap_or(false),
        album_id: value["album_id"].as_i64().unwrap_or(0),
        artist_id: value["artist_id"].as_i64().unwrap_or(0),
        file: String::new(),
        plays: 0,
        added: value["added"].as_i64().unwrap_or(0),
        place: value["place"].as_i64().unwrap_or(index as i64),
        downloaded: false,
    })
}

fn write_cache(out: &mut impl Write, entry: &CachedPlaylist) -> io::Result<()> {
    out.write_all(b"{\"version\":")?;
    write!(out, "{CACHE_VERSION}")?;
    out.write_all(b",\"changed\":")?;
    write!(out, "{}", entry.changed)?;
    out.write_all(b",\"info\":")?;
    serde_json::to_writer(&mut *out, &entry.info)?;
    out.write_all(b",\"songs\":[")?;
    for (index, song) in entry.songs.iter().enumerate() {
        if index > 0 {
            out.write_all(b",")?;
        }
        serde_json::to_writer(&mut *out, &song_to_cache_json(song))?;
    }
    out.write_all(b"]}")
}

fn parse_cache(value: &Value) -> Option<CachedPlaylist> {
    if value["version"].as_u64() != Some(CACHE_VERSION) {
        return None;
    }
    let info = value["info"].clone();
    if !info.is_object() {
        return None;
    }
    let changed = value["changed"].as_i64().unwrap_or(0);
    let mut songs: Vec<Song> = value["songs"]
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(index, one)| song_from_cache_json(one, index))
        .collect();
    enji_kit::dress_all(&mut songs);
    Some(CachedPlaylist {
        changed,
        info,
        songs,
    })
}

/// Load a previously cached playlist from disk, silently returning `None` on
/// missing/corrupt files.
pub(super) fn load_cache(uid: i64, id: i64) -> Option<CachedPlaylist> {
    let path = cache_path(uid, id);
    let text = fs::read_to_string(&path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let parsed = parse_cache(&value)?;
    if let Ok(file) = fs::OpenOptions::new().write(true).open(&path) {
        let _ = file.set_modified(SystemTime::now());
    }
    Some(parsed)
}

/// Persist `entry` atomically and prune the cache directory to an LRU cap.
pub(super) fn save_cache(uid: i64, id: i64, entry: &CachedPlaylist) {
    let dir = cache_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!("{uid}-{id}.{}.{seq}.tmp", std::process::id()));
    let target = cache_path(uid, id);
    let save = || -> io::Result<()> {
        let mut out = BufWriter::new(fs::File::create(&temp)?);
        write_cache(&mut out, entry)?;
        out.flush()?;
        drop(out);
        fs::rename(&temp, &target)
    };
    if save().is_err() {
        let _ = fs::remove_file(&temp);
        return;
    }
    prune_cache_dir(&dir);
}

/// Delete a playlist's disk cache, e.g. after deleting the playlist.
pub(super) fn remove_cache(uid: i64, id: i64) {
    let _ = fs::remove_file(cache_path(uid, id));
}

fn prune_cache_dir(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                return None;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some((path, modified))
        })
        .collect();
    if files.len() <= MAX_CACHED_PLAYLISTS {
        return;
    }
    files.sort_by_key(|(_, modified)| *modified);
    let excess = files.len() - MAX_CACHED_PLAYLISTS;
    for (path, _) in files.into_iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, added: i64, place: i64) -> TrackEntry {
        TrackEntry { id, added, place }
    }

    #[test]
    fn plan_tracks_presorts_default_and_added_and_defers_name() {
        let tracks = vec![entry(10, 100, 0), entry(20, 300, 1), entry(30, 200, 2)];

        let (planned, presorted) = plan_tracks(&tracks, &SongOrder::Default, true);
        assert!(presorted);
        assert_eq!(
            planned.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![30, 20, 10]
        );

        let (planned, presorted) = plan_tracks(&tracks, &SongOrder::Added, false);
        assert!(presorted);
        assert_eq!(
            planned.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![20, 30, 10]
        );

        let (planned, presorted) = plan_tracks(&tracks, &SongOrder::Name, false);
        assert!(!presorted);
        assert_eq!(
            planned.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![10, 20, 30]
        );
    }

    #[test]
    fn cache_round_trips_metadata_and_songs() {
        let info = slim_info(&json!({
            "id": 42,
            "name": "Night",
            "coverImgUrl": "https://example.com/c.jpg",
            "trackCount": 1,
            "playCount": 99,
            "description": "Calm",
            "trackUpdateTime": 123456,
            "trackIds": [{ "id": 1, "at": 900 }],
            "creator": { "userId": 7, "nickname": "Alice", "avatarUrl": "https://example.com/a.jpg" }
        }));
        assert!(info.get("trackIds").is_none());

        let song = Song {
            id: 1,
            index: 0,
            rank: 1,
            name: "Track".into(),
            artists: "Singer".into(),
            album: "Disk".into(),
            cover: MediaSource::new("https://example.com/1.jpg"),
            artwork: MediaSource::new("https://example.com/1_big.jpg"),
            seconds: 215.0,
            duration: "3:35".into(),
            unavailable: true,
            album_id: 11,
            artist_id: 22,
            file: String::new(),
            plays: 0,
            added: 900,
            place: 0,
            downloaded: false,
        };
        let cached = CachedPlaylist {
            changed: 123456,
            info,
            songs: vec![song],
        };
        let mut bytes = Vec::new();
        write_cache(&mut bytes, &cached).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        let restored = parse_cache(&value).unwrap();
        assert_eq!(restored.changed, 123456);
        assert_eq!(restored.songs.len(), 1);
        assert_eq!(restored.songs[0].id, 1);
        assert_eq!(restored.songs[0].added, 900);
        assert!(restored.songs[0].unavailable);
    }

    #[test]
    fn assemble_diff_updates_added_and_place_for_reused_tracks() {
        let old = Song {
            id: 5,
            index: 0,
            rank: 1,
            name: "A".into(),
            artists: "B".into(),
            album: "C".into(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 100.0,
            duration: "1:40".into(),
            unavailable: false,
            album_id: 0,
            artist_id: 0,
            file: String::new(),
            plays: 0,
            added: 10,
            place: 3,
            downloaded: false,
        };
        let pool = HashMap::from([(5, old)]);
        let assembled = assemble_diff(&[entry(5, 999, 0)], &pool);
        assert_eq!(assembled.len(), 1);
        assert_eq!(assembled[0].added, 999);
        assert_eq!(assembled[0].place, 0);
        assert_eq!(assembled[0].rank, 1);
    }
}
