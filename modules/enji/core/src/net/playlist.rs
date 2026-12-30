//! Playlist loading helpers: persistent disk cache with LRU pruning,
//! `trackIds` pre-sorting and incremental diffing, and sliding-window
//! concurrent `song_detail` fetching with per-batch timeout and retry.

use crate::store;
use bern::media::MediaSource;
use enji_kit::convert;
use enji_protocol::enji::{Song, SongArtist, SongOrder};
use ncm_api_rs::{ApiClient, CryptoType};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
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

const CACHE_VERSION: u64 = 2;
const MAX_CACHED_PLAYLISTS: usize = 40;
/// Maximum number of full playlists retained in RAM (disk cache keeps up to 40).
pub(crate) const MAX_MEMORY_PLAYLISTS: usize = 2;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const OUTLINE_RETRIES: [Duration; 1] = [Duration::from_millis(400)];
const BATCH_RETRIES: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(800)];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Bounded in-memory LRU cache for recently opened playlists.
/// Most recently used entry stays at the front; least recently used is evicted
/// from the back once `capacity` is exceeded (the 40-entry disk cache remains
/// as fallback).
pub(crate) struct PlaylistLru {
    entries: VecDeque<((i64, i64), CachedPlaylist)>,
    capacity: usize,
}

impl Default for PlaylistLru {
    fn default() -> Self {
        Self::with_capacity(MAX_MEMORY_PLAYLISTS)
    }
}

impl PlaylistLru {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            entries: VecDeque::with_capacity(cap),
            capacity: cap,
        }
    }

    fn promote(&mut self, key: &(i64, i64)) -> bool {
        let Some(pos) = self.entries.iter().position(|(k, _)| k == key) else {
            return false;
        };
        if pos > 0
            && let Some(entry) = self.entries.remove(pos)
        {
            self.entries.push_front(entry);
        }
        true
    }

    pub(crate) fn get(&mut self, key: &(i64, i64)) -> Option<&CachedPlaylist> {
        self.promote(key).then(|| &self.entries[0].1)
    }

    pub(crate) fn get_mut(&mut self, key: &(i64, i64)) -> Option<&mut CachedPlaylist> {
        self.promote(key).then(|| &mut self.entries[0].1)
    }

    pub(crate) fn insert(&mut self, key: (i64, i64), value: CachedPlaylist) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        }
        self.entries.push_front((key, value));
        while self.entries.len() > self.capacity {
            self.entries.pop_back();
        }
    }

    pub(crate) fn remove(&mut self, key: &(i64, i64)) -> Option<CachedPlaylist> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        self.entries.remove(pos).map(|(_, value)| value)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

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
            artist_list: Vec::new(),
            album: String::new(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 0.0,
            duration: String::new(),
            unavailable: false,
            vip: false,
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
        let option = enji_kit::request_option(CryptoType::Eapi);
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
        let query = enji_kit::query().param("ids", &asked);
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

#[derive(serde::Serialize)]
struct CachedArtistRef<'a> {
    id: i64,
    name: &'a str,
}

#[derive(serde::Serialize)]
struct CachedSongRef<'a> {
    id: i64,
    name: &'a str,
    artists: &'a str,
    artist_list: Vec<CachedArtistRef<'a>>,
    album: &'a str,
    cover: &'a str,
    artwork: &'a str,
    seconds: f64,
    unavailable: bool,
    vip: bool,
    album_id: i64,
    artist_id: i64,
    added: i64,
    place: i64,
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
        let row = CachedSongRef {
            id: song.id,
            name: &song.name,
            artists: &song.artists,
            artist_list: song
                .artist_list
                .iter()
                .map(|artist| CachedArtistRef {
                    id: artist.id,
                    name: &artist.name,
                })
                .collect(),
            album: &song.album,
            cover: &song.cover.url,
            artwork: &song.artwork.url,
            seconds: song.seconds,
            unavailable: song.unavailable,
            vip: song.vip,
            album_id: song.album_id,
            artist_id: song.artist_id,
            added: song.added,
            place: song.place,
        };
        serde_json::to_writer(&mut *out, &row)?;
    }
    out.write_all(b"]}")
}

#[derive(serde::Deserialize)]
struct CachedArtistRow {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: String,
}

#[derive(serde::Deserialize)]
struct CachedSongRow {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    artists: String,
    #[serde(default)]
    artist_list: Vec<CachedArtistRow>,
    #[serde(default)]
    album: String,
    #[serde(default)]
    cover: String,
    #[serde(default)]
    artwork: String,
    #[serde(default)]
    seconds: f64,
    #[serde(default)]
    unavailable: bool,
    #[serde(default)]
    vip: bool,
    #[serde(default)]
    album_id: i64,
    #[serde(default)]
    artist_id: i64,
    #[serde(default)]
    added: i64,
    #[serde(default)]
    place: Option<i64>,
}

#[derive(serde::Deserialize)]
struct CachedPlaylistFile {
    #[serde(default)]
    version: u64,
    #[serde(default)]
    changed: i64,
    #[serde(default)]
    info: Value,
    #[serde(default)]
    songs: Vec<CachedSongRow>,
}

impl CachedSongRow {
    fn into_song(self, index: usize) -> Option<Song> {
        if self.id == 0 {
            return None;
        }
        let place = self.place.unwrap_or(index as i64);
        let artist_list: Vec<SongArtist> = self
            .artist_list
            .into_iter()
            .filter(|artist| !artist.name.trim().is_empty())
            .map(|artist| SongArtist {
                id: artist.id,
                name: artist.name,
            })
            .collect();
        let artist_id = if self.artist_id > 0 {
            self.artist_id
        } else {
            artist_list
                .iter()
                .find(|artist| artist.id > 0)
                .map_or(0, |artist| artist.id)
        };
        Some(Song {
            id: self.id,
            index: index as i64,
            rank: index as i64 + 1,
            name: self.name,
            artists: self.artists,
            artist_list,
            album: self.album,
            cover: MediaSource::new(self.cover),
            artwork: MediaSource::new(self.artwork),
            seconds: self.seconds,
            duration: convert::clock(self.seconds),
            unavailable: self.unavailable,
            vip: self.vip,
            album_id: self.album_id,
            artist_id,
            file: String::new(),
            plays: 0,
            added: self.added,
            place,
            downloaded: false,
        })
    }
}

fn parse_cache_file(file: CachedPlaylistFile) -> Option<CachedPlaylist> {
    if file.version != CACHE_VERSION || !file.info.is_object() {
        return None;
    }
    let mut songs: Vec<Song> = file
        .songs
        .into_iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let mut song = row.into_song(index)?;
            crate::store::relocate_song(&mut song);
            Some(song)
        })
        .collect();
    enji_kit::dress_all(&mut songs);
    songs.shrink_to_fit();
    Some(CachedPlaylist {
        changed: file.changed,
        info: file.info,
        songs,
    })
}

/// Load a previously cached playlist from disk, silently returning `None` on
/// missing/corrupt files.
pub(super) fn load_cache(uid: i64, id: i64) -> Option<CachedPlaylist> {
    let path = cache_path(uid, id);
    let file = fs::File::open(&path).ok()?;
    let reader = io::BufReader::new(file);
    let parsed_file: CachedPlaylistFile = serde_json::from_reader(reader).ok()?;
    let parsed = parse_cache_file(parsed_file)?;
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
            artists: "Singer A / Singer B".into(),
            artist_list: vec![
                SongArtist { id: 22, name: "Singer A".into() },
                SongArtist { id: 33, name: "Singer B".into() },
            ],
            album: "Disk".into(),
            cover: MediaSource::new("https://example.com/1.jpg"),
            artwork: MediaSource::new("https://example.com/1_big.jpg"),
            seconds: 215.0,
            duration: "3:35".into(),
            unavailable: true,
            vip: true,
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
        let file: CachedPlaylistFile = serde_json::from_slice(&bytes).unwrap();
        let restored = parse_cache_file(file).unwrap();
        assert_eq!(restored.changed, 123456);
        assert_eq!(restored.songs.len(), 1);
        assert_eq!(restored.songs[0].id, 1);
        assert_eq!(restored.songs[0].added, 900);
        assert!(restored.songs[0].unavailable);
        assert!(restored.songs[0].vip);
        assert_eq!(restored.songs[0].artist_list.len(), 2);
        assert_eq!(restored.songs[0].artist_list[1].id, 33);

        // Legacy cache rows without `artist_list` must still parse cleanly.
        let legacy_json = json!({
            "version": CACHE_VERSION,
            "changed": 123456,
            "info": { "id": 1, "name": "Legacy" },
            "songs": [{
                "id": 9,
                "name": "Old Track",
                "artists": "Old Singer",
                "album": "Old Disk",
                "cover": "",
                "artwork": "",
                "seconds": 180.0,
                "unavailable": false,
                "album_id": 11,
                "artist_id": 22,
                "added": 100,
                "place": 0
            }]
        });
        let legacy_file: CachedPlaylistFile = serde_json::from_value(legacy_json).unwrap();
        let legacy_restored = parse_cache_file(legacy_file).unwrap();
        assert_eq!(legacy_restored.songs.len(), 1);
        assert_eq!(legacy_restored.songs[0].artist_id, 22);
        assert!(legacy_restored.songs[0].artist_list.is_empty());
        assert!(!legacy_restored.songs[0].vip);
    }

    #[test]
    fn assemble_diff_updates_added_and_place_for_reused_tracks() {
        let old = Song {
            id: 5,
            index: 0,
            rank: 1,
            name: "A".into(),
            artists: "B".into(),
            artist_list: Vec::new(),
            album: "C".into(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 100.0,
            duration: "1:40".into(),
            unavailable: false,
            vip: false,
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

    #[test]
    fn playlist_lru_evicts_least_recently_used_and_promotes_on_access() {
        let make = |changed: i64| CachedPlaylist {
            changed,
            info: json!({}),
            songs: Vec::new(),
        };
        let mut lru = PlaylistLru::with_capacity(3);
        lru.insert((1, 10), make(10));
        lru.insert((1, 20), make(20));
        lru.insert((1, 30), make(30));
        assert_eq!(lru.len(), 3);

        // Accessing (1, 10) promotes it to MRU so (1, 20) becomes the LRU victim.
        assert_eq!(lru.get(&(1, 10)).unwrap().changed, 10);
        lru.insert((1, 40), make(40));
        assert_eq!(lru.len(), 3);
        assert!(lru.get(&(1, 20)).is_none());
        assert!(lru.get(&(1, 10)).is_some());
        assert!(lru.get(&(1, 30)).is_some());
        assert!(lru.get(&(1, 40)).is_some());

        // Mutating via get_mut also refreshes recency.
        lru.get_mut(&(1, 10)).unwrap().changed = 11;
        lru.insert((1, 50), make(50));
        assert!(lru.get(&(1, 30)).is_none());
        assert_eq!(lru.get(&(1, 10)).unwrap().changed, 11);

        assert!(lru.remove(&(1, 40)).is_some());
        assert_eq!(lru.len(), 2);

        let mut default_lru = PlaylistLru::default();
        default_lru.insert((1, 1), make(1));
        default_lru.insert((1, 2), make(2));
        default_lru.insert((1, 3), make(3));
        assert_eq!(MAX_MEMORY_PLAYLISTS, 2);
        assert_eq!(default_lru.len(), 2);
        assert!(default_lru.get(&(1, 1)).is_none());
    }
}
