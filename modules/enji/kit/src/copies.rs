//! The local copies of songs: a song from NetEase with a file here plays
//! from the file and shows its tags.

use enji_protocol::enji::Song;
use std::sync::Arc;

/// A song's name and first singer, as two copies of it are compared:
/// without case or spaces.
pub fn name_key(title: &str, artists: &str) -> String {
    let first = artists
        .split(['/', ';', ',', '、', '&', '，'])
        .next()
        .unwrap_or("")
        .split(" feat")
        .next()
        .unwrap_or("");
    let squash = |text: &str| text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect::<String>();
    format!("{}\u{1f}{}", squash(title), squash(first))
}

/// Whether two lengths in seconds are of one recording.
pub fn near(a: f64, b: f64) -> bool {
    a <= 0.0 || b <= 0.0 || (a - b).abs() < 3.0
}

/// The local copies of songs, for songs from NetEase to be played from
/// them and shown with their tags. Stores each unique `Song` once and indexes
/// it by file URL, NetEase id, and normalized name key.
#[derive(Default)]
struct Copies {
    songs: Vec<Arc<Song>>,
    by_file: std::collections::HashMap<String, usize>,
    by_id: std::collections::HashMap<i64, usize>,
    by_name: std::collections::HashMap<String, Vec<usize>>,
}

static COPIES: std::sync::RwLock<Option<Copies>> = std::sync::RwLock::new(None);

/// The copies known now: those of `songs`, the library's songs.
pub fn set_copies(songs: &[Song]) {
    let mut copies = Copies {
        songs: Vec::with_capacity(songs.len()),
        by_file: std::collections::HashMap::with_capacity(songs.len()),
        by_id: std::collections::HashMap::new(),
        by_name: std::collections::HashMap::new(),
    };
    for song in songs {
        let idx = copies.songs.len();
        copies.songs.push(Arc::new(song.clone()));
        if !song.file.is_empty() {
            copies.by_file.insert(song.file.clone(), idx);
        }
        if song.id > 0 {
            copies.by_id.insert(song.id, idx);
        } else {
            copies
                .by_name
                .entry(name_key(&song.name, &song.artists))
                .or_default()
                .push(idx);
        }
    }
    *COPIES.write().unwrap_or_else(|e| e.into_inner()) = Some(copies);
    crate::redressed();
}

/// Whether the local library currently contains a copy at `url`.
pub fn has_file(url: &str) -> bool {
    let copies = COPIES.read().unwrap_or_else(|e| e.into_inner());
    copies.as_ref().is_some_and(|copies| copies.by_file.contains_key(url))
}

/// Filter the local library songs in place under a read lock, cloning only the
/// matching songs instead of copying the entire library or `enji::State`.
pub fn filter(mut predicate: impl FnMut(&Song) -> bool) -> Vec<Song> {
    let copies = COPIES.read().unwrap_or_else(|e| e.into_inner());
    let Some(copies) = copies.as_ref() else {
        return Vec::new();
    };
    copies
        .songs
        .iter()
        .filter(|song| predicate(song))
        .map(|song| (**song).clone())
        .collect()
}

/// A song from NetEase with a copy here: played from the file, shown with
/// its tags, its cover kept when the file has none. If a song still points to
/// a local file that has been removed from the library, its stale `file` and
/// `downloaded` fields are cleared and rebound if another local copy exists.
pub fn dress(song: &mut Song) {
    let copies = COPIES.read().unwrap_or_else(|e| e.into_inner());
    let Some(copies) = copies.as_ref() else { return };
    if !song.file.is_empty() {
        if let Some(&idx) = copies.by_file.get(&song.file) {
            song.downloaded = copies.songs[idx].downloaded;
            return;
        }
        song.file.clear();
        song.downloaded = false;
    }
    let copy = if song.id > 0 {
        copies.by_id.get(&song.id).map(|&idx| &copies.songs[idx])
    } else {
        None
    }
    .or_else(|| {
        copies
            .by_name
            .get(&name_key(&song.name, &song.artists))?
            .iter()
            .map(|&idx| &copies.songs[idx])
            .find(|copy| copy.id < 0 && near(copy.seconds, song.seconds))
    });
    if let Some(copy) = copy {
        song.file = copy.file.clone();
        song.downloaded = copy.downloaded;
        song.name = copy.name.clone();
        if !copy.artists.is_empty() {
            song.artists = copy.artists.clone();
        }
        if !copy.album.is_empty() {
            song.album = copy.album.clone();
        }
        if !copy.cover.url.is_empty() && copy.cover.url.starts_with("file:") {
            song.cover = copy.cover.clone();
            song.artwork = copy.artwork.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bern::media::MediaSource;

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn sample_song(id: i64, name: &str, file: &str, downloaded: bool) -> Song {
        Song {
            id,
            index: 0,
            rank: 1,
            name: name.into(),
            artists: "Artist".into(),
            artist_list: Vec::new(),
            album: "Album".into(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 200.0,
            duration: "3:20".into(),
            unavailable: false,
            vip: false,
            album_id: 0,
            artist_id: 0,
            file: file.into(),
            plays: 0,
            added: 0,
            place: 0,
            downloaded,
        }
    }

    #[test]
    fn dress_clears_removed_download_and_rebinds_remaining_copy() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dl = sample_song(42, "Song", "file:///Music/Enji/Song.flac", true);
        set_copies(&[dl]);

        let mut song = sample_song(42, "Song", "", false);
        dress(&mut song);
        assert_eq!(song.file, "file:///Music/Enji/Song.flac");
        assert!(song.downloaded);

        // Removing the download with another manual copy left rebinds it cleanly.
        let manual = sample_song(42, "Song", "file:///Music/Manual/Song.mp3", false);
        set_copies(&[manual]);
        dress(&mut song);
        assert_eq!(song.file, "file:///Music/Manual/Song.mp3");
        assert!(!song.downloaded);

        // Removing all local copies clears both file and downloaded.
        set_copies(&[]);
        dress(&mut song);
        assert!(song.file.is_empty());
        assert!(!song.downloaded);
    }

    #[test]
    fn copies_stores_each_song_once_and_indexes_unmatched_by_name() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let matched = sample_song(100, "Matched", "file:///Music/matched.flac", false);
        let unmatched = sample_song(-1, "Unmatched", "file:///Music/unmatched.mp3", false);
        set_copies(&[matched, unmatched]);

        {
            let guard = COPIES.read().unwrap();
            let copies = guard.as_ref().unwrap();
            assert_eq!(copies.songs.len(), 2);
            assert_eq!(copies.by_file.len(), 2);
            assert_eq!(copies.by_id.len(), 1);
            // Only unmatched (`id < 0`) tracks need name-key fallback indexing.
            assert_eq!(copies.by_name.len(), 1);
        }

        let mut online = sample_song(999, "Unmatched", "", false);
        dress(&mut online);
        assert_eq!(online.file, "file:///Music/unmatched.mp3");
    }

    #[test]
    fn filter_clones_only_matching_local_copies() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let a = sample_song(1, "Night Train", "file:///Music/a.flac", false);
        let b = sample_song(2, "Morning Light", "file:///Music/b.flac", false);
        set_copies(&[a, b]);

        let matched = filter(|song| song.name.contains("Light"));
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, 2);
        set_copies(&[]);
    }
}
