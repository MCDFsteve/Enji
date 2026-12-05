//! The local copies of songs: a song from NetEase with a file here plays
//! from the file and shows its tags.

use enji_protocol::enji::Song;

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
/// them and shown with their tags.
#[derive(Default)]
struct Copies {
    by_file: std::collections::HashMap<String, Song>,
    by_id: std::collections::HashMap<i64, Song>,
    by_name: std::collections::HashMap<String, Vec<Song>>,
}

static COPIES: std::sync::RwLock<Option<Copies>> = std::sync::RwLock::new(None);

/// The copies known now: those of `songs`, the library's songs.
pub fn set_copies(songs: &[Song]) {
    let mut copies = Copies::default();
    for song in songs {
        if !song.file.is_empty() {
            copies.by_file.insert(song.file.clone(), song.clone());
        }
        if song.id > 0 {
            copies.by_id.insert(song.id, song.clone());
        }
        copies.by_name.entry(name_key(&song.name, &song.artists)).or_default().push(song.clone());
    }
    *COPIES.write().unwrap_or_else(|e| e.into_inner()) = Some(copies);
    crate::redressed();
}

/// Whether the local library currently contains a copy at `url`.
pub fn has_file(url: &str) -> bool {
    let copies = COPIES.read().unwrap_or_else(|e| e.into_inner());
    copies.as_ref().is_some_and(|copies| copies.by_file.contains_key(url))
}

/// A song from NetEase with a copy here: played from the file, shown with
/// its tags, its cover kept when the file has none. If a song still points to
/// a local file that has been removed from the library, its stale `file` and
/// `downloaded` fields are cleared and rebound if another local copy exists.
pub fn dress(song: &mut Song) {
    let copies = COPIES.read().unwrap_or_else(|e| e.into_inner());
    let Some(copies) = copies.as_ref() else { return };
    if !song.file.is_empty() {
        if let Some(copy) = copies.by_file.get(&song.file) {
            song.downloaded = copy.downloaded;
            return;
        }
        song.file.clear();
        song.downloaded = false;
    }
    let copy = if song.id > 0 {
        copies.by_id.get(&song.id)
    } else {
        None
    }
    .or_else(|| {
        copies
            .by_name
            .get(&name_key(&song.name, &song.artists))?
            .iter()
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

    fn sample_song(id: i64, name: &str, file: &str, downloaded: bool) -> Song {
        Song {
            id,
            index: 0,
            rank: 1,
            name: name.into(),
            artists: "Artist".into(),
            album: "Album".into(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 200.0,
            duration: "3:20".into(),
            unavailable: false,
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
}
