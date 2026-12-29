//! Local playlists and local liked songs stored on this device.
//!
//! Local playlists use negative IDs so they never collide with NetEase
//! playlists (`id > 0`) or the "none" sentinel (`id == 0`):
//! - [`LOCAL_LIKED_ID`] (`-1`) is the device's local "Liked Music" list.
//! - User-created local playlists use decrementing negative IDs (`<= -2`).

use crate::store;
use bern::media::MediaSource;
use enji_kit::convert;
use enji_protocol::enji::{Playlist, Song};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

/// Reserved ID for the device-local "Liked Music" playlist.
pub const LOCAL_LIKED_ID: i64 = -1;
const FIRST_USER_ID: i64 = -2;
const FILE: &str = "local_playlists.json";
const DEFAULT_LIKED_NAME: &str = "我喜欢的音乐";

pub fn is_local(id: i64) -> bool {
    id < 0
}

pub fn is_local_liked(id: i64) -> bool {
    id == LOCAL_LIKED_ID
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Whether two `Song` values represent the same track, even across local
/// NetEase matching (when `id` changes from a negative file hash to a positive
/// NetEase ID while `file` stays the same).
pub fn same_song(a: &Song, b: &Song) -> bool {
    if !a.file.is_empty() && !b.file.is_empty() && a.file == b.file {
        return true;
    }
    a.id != 0 && b.id != 0 && a.id == b.id
}

#[derive(Clone, Debug)]
pub struct LocalPlaylistEntry {
    pub song: Song,
    pub added: i64,
}

#[derive(Clone, Debug)]
pub struct LocalPlaylistRecord {
    pub id: i64,
    pub name: String,
    pub description: String,
    /// Custom cover URL (`file:...` inside `covers/playlists/`); empty means
    /// fall back to the first song's cover, matching NetEase playlists.
    pub cover: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub entries: Vec<LocalPlaylistEntry>,
}

impl LocalPlaylistRecord {
    fn default_liked() -> Self {
        Self {
            id: LOCAL_LIKED_ID,
            name: DEFAULT_LIKED_NAME.to_string(),
            description: String::new(),
            cover: String::new(),
            created_at: 0,
            updated_at: 0,
            entries: Vec::new(),
        }
    }

    pub fn effective_cover(&self) -> MediaSource {
        if !self.cover.is_empty() {
            let valid = if self.cover.starts_with("file:") {
                bern::files::file_path(&self.cover).is_some_and(|p| p.is_file())
            } else {
                true
            };
            if valid {
                return MediaSource::new(self.cover.clone());
            }
        }
        for entry in &self.entries {
            if !entry.song.cover.url.is_empty() {
                return entry.song.cover.clone();
            }
            if !entry.song.artwork.url.is_empty() {
                return entry.song.artwork.clone();
            }
        }
        MediaSource::new("")
    }

    pub fn summary(&self) -> Playlist {
        let count = self.entries.len();
        let detail = if count == 0 {
            "0 首".to_string()
        } else {
            format!("{count} 首")
        };
        Playlist {
            id: self.id,
            name: self.name.clone(),
            cover: self.effective_cover(),
            detail,
            owned: true,
            liked: is_local_liked(self.id),
        }
    }

    pub fn meta(&self) -> String {
        format!("{} 首", self.entries.len())
    }

    fn to_json(&self) -> Value {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|entry| {
                json!({
                    "song": convert::song_json(&entry.song),
                    "added": entry.added,
                })
            })
            .collect();
        json!({
            "id": self.id,
            "name": self.name,
            "description": self.description,
            "cover": self.cover,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
            "entries": entries,
        })
    }

    fn from_json(value: &Value, forced_id: Option<i64>) -> Option<(Self, bool)> {
        let id = forced_id.or_else(|| value["id"].as_i64()).filter(|&id| id < 0)?;
        let default_name = if is_local_liked(id) { DEFAULT_LIKED_NAME } else { "" };
        let name = value["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_name)
            .to_string();
        if name.is_empty() {
            return None;
        }
        let description = value["description"].as_str().unwrap_or("").to_string();
        let mut cover = value["cover"].as_str().unwrap_or("").to_string();
        let mut changed = false;
        if let Some(relocated) = store::relocate_file_url(&cover) {
            cover = relocated;
            changed = true;
        }
        let created_at = value["created_at"].as_i64().unwrap_or(0);
        let updated_at = value["updated_at"].as_i64().unwrap_or(0);
        let mut entries = Vec::new();
        if let Some(list) = value["entries"].as_array() {
            for (idx, item) in list.iter().enumerate() {
                let mut song = convert::song_from_json(&item["song"], idx);
                if song.id == 0 && song.file.is_empty() {
                    continue;
                }
                if store::relocate_song(&mut song) {
                    changed = true;
                }
                let added = item["added"].as_i64().unwrap_or(0);
                entries.push(LocalPlaylistEntry { song, added });
            }
        }
        Some((
            Self {
                id,
                name,
                description,
                cover,
                created_at,
                updated_at,
                entries,
            },
            changed,
        ))
    }
}

pub struct LocalPlaylists {
    next_id: i64,
    liked: LocalPlaylistRecord,
    lists: Vec<LocalPlaylistRecord>,
}

impl Default for LocalPlaylists {
    fn default() -> Self {
        Self {
            next_id: FIRST_USER_ID,
            liked: LocalPlaylistRecord::default_liked(),
            lists: Vec::new(),
        }
    }
}

impl LocalPlaylists {
    pub fn load() -> Self {
        let value = enji_kit::store::read(FILE);
        if !value.is_object() {
            return Self::default();
        }
        let mut changed = false;
        let liked = match LocalPlaylistRecord::from_json(&value["liked"], Some(LOCAL_LIKED_ID)) {
            Some((rec, relocated)) => {
                changed |= relocated;
                rec
            }
            None => LocalPlaylistRecord::default_liked(),
        };
        let mut lists = Vec::new();
        let mut min_id = FIRST_USER_ID + 1;
        if let Some(arr) = value["lists"].as_array() {
            for item in arr {
                if let Some((rec, relocated)) = LocalPlaylistRecord::from_json(item, None) {
                    if rec.id >= LOCAL_LIKED_ID {
                        continue;
                    }
                    changed |= relocated;
                    if rec.id < min_id {
                        min_id = rec.id;
                    }
                    lists.push(rec);
                }
            }
        }
        let stored_next = value["next_id"].as_i64().unwrap_or(FIRST_USER_ID);
        let next_id = stored_next.min(FIRST_USER_ID).min(min_id - 1);
        let loaded = Self { next_id, liked, lists };
        if changed {
            loaded.save();
        }
        loaded
    }

    pub fn save(&self) {
        let lists: Vec<Value> = self.lists.iter().map(LocalPlaylistRecord::to_json).collect();
        let payload = json!({
            "version": 1,
            "next_id": self.next_id,
            "liked": self.liked.to_json(),
            "lists": lists,
        });
        enji_kit::store::write(FILE, &payload);
    }

    pub fn liked_summary(&self) -> Playlist {
        self.liked.summary()
    }

    pub fn list_summaries(&self) -> Vec<Playlist> {
        self.lists.iter().map(LocalPlaylistRecord::summary).collect()
    }

    pub fn record(&self, id: i64) -> Option<&LocalPlaylistRecord> {
        if is_local_liked(id) {
            Some(&self.liked)
        } else {
            self.lists.iter().find(|list| list.id == id)
        }
    }

    fn record_mut(&mut self, id: i64) -> Option<&mut LocalPlaylistRecord> {
        if is_local_liked(id) {
            Some(&mut self.liked)
        } else {
            self.lists.iter_mut().find(|list| list.id == id)
        }
    }

    pub fn summary(&self, id: i64) -> Option<Playlist> {
        self.record(id).map(LocalPlaylistRecord::summary)
    }

    pub fn exists(&self, id: i64) -> bool {
        self.record(id).is_some()
    }

    pub fn songs(&self, id: i64) -> Option<Vec<Song>> {
        let rec = self.record(id)?;
        let mut songs: Vec<Song> = rec
            .entries
            .iter()
            .enumerate()
            .map(|(idx, entry)| {
                let mut song = entry.song.clone();
                enji_kit::copies::dress(&mut song);
                song.place = idx as i64;
                song.index = idx as i64;
                song.rank = idx as i64 + 1;
                song.added = entry.added;
                crate::covers::localized(song)
            })
            .collect();
        enji_kit::plays::dress(&mut songs);
        Some(songs)
    }

    pub fn create(&mut self, name: String) -> Playlist {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_sub(1);
        let now = now_millis();
        let rec = LocalPlaylistRecord {
            id,
            name,
            description: String::new(),
            cover: String::new(),
            created_at: now,
            updated_at: now,
            entries: Vec::new(),
        };
        let summary = rec.summary();
        self.lists.insert(0, rec);
        self.save();
        summary
    }

    pub fn delete(&mut self, id: i64) -> Option<Playlist> {
        if is_local_liked(id) {
            return None;
        }
        let pos = self.lists.iter().position(|list| list.id == id)?;
        let removed = self.lists.remove(pos);
        let summary = removed.summary();
        remove_cover_file(&removed.cover);
        self.save();
        Some(summary)
    }

    pub fn update_info(&mut self, id: i64, name: String, description: String) -> Option<Playlist> {
        let rec = self.record_mut(id)?;
        rec.name = name;
        rec.description = description;
        rec.updated_at = now_millis();
        let summary = rec.summary();
        self.save();
        Some(summary)
    }

    pub fn set_cover(&mut self, id: i64, cover_url: String) -> Option<Playlist> {
        let rec = self.record_mut(id)?;
        let old = std::mem::replace(&mut rec.cover, cover_url);
        rec.updated_at = now_millis();
        if old != rec.cover {
            remove_cover_file(&old);
        }
        let summary = rec.summary();
        self.save();
        Some(summary)
    }

    /// Add `song` to the head of local playlist `id`.
    /// Returns `Ok((playlist_name, inserted))` where `inserted == false` means
    /// the song was already present (deduplicated).
    pub fn add_song(&mut self, id: i64, song: Song) -> Result<(String, bool), String> {
        let Some(rec) = self.record_mut(id) else {
            return Err("本地歌单不存在".to_string());
        };
        let name = rec.name.clone();
        if rec.entries.iter().any(|entry| same_song(&entry.song, &song)) {
            return Ok((name, false));
        }
        let now = now_millis();
        rec.entries.insert(0, LocalPlaylistEntry { song, added: now });
        rec.updated_at = now;
        self.save();
        Ok((name, true))
    }

    /// Remove `target` from local playlist `id`.
    /// Returns `Some((playlist_name, removed))`.
    pub fn remove_song(&mut self, id: i64, target: &Song) -> Option<(String, bool)> {
        let rec = self.record_mut(id)?;
        let name = rec.name.clone();
        let before = rec.entries.len();
        rec.entries.retain(|entry| !same_song(&entry.song, target));
        let removed = rec.entries.len() < before;
        if removed {
            rec.updated_at = now_millis();
            self.save();
        }
        Some((name, removed))
    }

    pub fn is_liked(&self, song: &Song) -> bool {
        self.liked.entries.iter().any(|entry| same_song(&entry.song, song))
    }

    pub fn set_liked(&mut self, song: &Song, like: bool) -> bool {
        if like {
            if self.is_liked(song) {
                return false;
            }
            let now = now_millis();
            self.liked.entries.insert(
                0,
                LocalPlaylistEntry {
                    song: song.clone(),
                    added: now,
                },
            );
            self.liked.updated_at = now;
            self.save();
            true
        } else {
            let before = self.liked.entries.len();
            self.liked.entries.retain(|entry| !same_song(&entry.song, song));
            if self.liked.entries.len() < before {
                self.liked.updated_at = now_millis();
                self.save();
                true
            } else {
                false
            }
        }
    }

    /// Refresh stored track metadata when the local music library is rescanned
    /// or a local track is matched/unmatched with NetEase.
    pub fn sync_with_library(&mut self, library_songs: &[Song]) -> bool {
        if library_songs.is_empty() {
            return false;
        }
        let by_file: HashMap<&str, &Song> = library_songs
            .iter()
            .filter(|song| !song.file.is_empty())
            .map(|song| (song.file.as_str(), song))
            .collect();
        if by_file.is_empty() {
            return false;
        }
        let mut changed = false;
        for rec in std::iter::once(&mut self.liked).chain(self.lists.iter_mut()) {
            for entry in &mut rec.entries {
                if !entry.song.file.is_empty()
                    && let Some(fresh) = by_file.get(entry.song.file.as_str())
                    && song_metadata_differs(&entry.song, fresh)
                {
                    let mut updated = (*fresh).clone();
                    updated.added = entry.added;
                    entry.song = updated;
                    changed = true;
                }
            }
            // Deduplicate if matching caused two entries to share an ID.
            let mut deduped: Vec<LocalPlaylistEntry> = Vec::with_capacity(rec.entries.len());
            for entry in rec.entries.drain(..) {
                if !deduped.iter().any(|kept| same_song(&kept.song, &entry.song)) {
                    deduped.push(entry);
                } else {
                    changed = true;
                }
            }
            rec.entries = deduped;
        }
        if changed {
            self.save();
        }
        changed
    }
}

fn song_metadata_differs(a: &Song, b: &Song) -> bool {
    a.id != b.id
        || a.name != b.name
        || a.artists != b.artists
        || a.album != b.album
        || a.album_id != b.album_id
        || a.artist_id != b.artist_id
        || a.cover.url != b.cover.url
        || a.artwork.url != b.artwork.url
        || a.downloaded != b.downloaded
        || a.artist_list != b.artist_list
}

fn covers_dir() -> PathBuf {
    store::dir().join("covers").join("playlists")
}

fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else {
        None
    }
}

/// Save raw image bytes as a local playlist cover inside `covers/playlists/`
/// and return its `file:` URL.
pub fn save_cover_bytes(id: i64, bytes: &[u8]) -> Result<String, String> {
    let ext = detect_image_ext(bytes)
        .ok_or_else(|| "请选择 JPG、PNG、WebP 或 GIF 格式的图片".to_string())?;
    let dir = covers_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建封面目录失败：{e}"))?;
    let abs_id = id.unsigned_abs();
    let ts = now_millis();
    let path = dir.join(format!("pl-{abs_id}-{ts}.{ext}"));
    let tmp = dir.join(format!("pl-{abs_id}-{ts}.{ext}.tmp"));
    fs::write(&tmp, bytes).map_err(|e| format!("保存封面失败：{e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("保存封面失败：{e}"))?;
    Ok(bern::resources::file_url(&path))
}

fn remove_cover_file(url: &str) {
    if !url.starts_with("file:") {
        return;
    }
    let Some(path) = bern::files::file_path(url) else {
        return;
    };
    if path.starts_with(covers_dir()) {
        let _ = fs::remove_file(path);
    }
}
