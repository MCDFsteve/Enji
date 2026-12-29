//! What Enji keeps on this computer: the account's cookie, readable only by
//! the user, and the QR code shown while signing in.

use std::{
    fs,
    path::{Path, PathBuf},
};
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "watchos", test))]
use std::path::Component;

pub use enji_kit::store::{cache_dir, cookie, dir};

fn cookie_path() -> PathBuf {
    dir().join("cookie.txt")
}

pub fn save_cookie(cookie: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir())?;
    fs::write(cookie_path(), cookie)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(cookie_path(), fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// The settings saved last, if any.
pub fn settings() -> serde_json::Value {
    enji_kit::store::read("settings.json")
}

pub fn save_settings(settings: &serde_json::Value) {
    enji_kit::store::write("settings.json", settings);
}

/// Directory storing user-imported custom font files (`.ttf`, `.otf`, `.ttc`).
pub fn fonts_dir() -> PathBuf {
    dir().join("fonts")
}

/// What was played, as it was kept.
pub fn history() -> Vec<serde_json::Value> {
    enji_kit::store::read("history.json")
        .as_array()
        .cloned()
        .unwrap_or_default()
}

pub fn save_history(entries: &[serde_json::Value]) {
    enji_kit::store::write("history.json", &serde_json::Value::Array(entries.to_vec()));
}

/// Where a phone looks for music: the app's own Documents folder, which
/// the Files app shows.
pub fn phone_music_dir() -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Documents"))
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "watchos", test))]
fn is_container_uuid(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// Split an Apple sandbox container path such as
/// `/var/mobile/Containers/Data/Application/<UUID>/<rest>` (or a Simulator
/// path `.../data/Containers/Data/Application/<UUID>/<rest>`) into
/// `(container_root, relative_subpath)`.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "watchos", test))]
fn split_apple_container(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let components: Vec<Component<'_>> = path.components().collect();
    for i in 0..components.len().saturating_sub(3) {
        let is_match = matches!(components[i], Component::Normal(s) if s == "Containers")
            && matches!(components[i + 1], Component::Normal(s) if s == "Data")
            && matches!(components[i + 2], Component::Normal(s) if s == "Application")
            && matches!(components[i + 3], Component::Normal(s) if s.to_str().is_some_and(is_container_uuid));
        if is_match {
            let root: PathBuf = components[..=i + 3].iter().copied().map(Component::as_os_str).collect();
            let rel: PathBuf = components[i + 4..].iter().copied().map(Component::as_os_str).collect();
            return Some((root, rel));
        }
    }
    None
}

/// Rebase a persisted Apple sandbox container path from an older container UUID
/// onto the current container. `Documents/...` rebases onto `docs_dir` when
/// available so it matches `phone_music_dir()` and `downloads::dir()` verbatim;
/// other container subpaths (such as `Library/Application Support/...`) rebase
/// onto `data_dir`'s container root so they match `store::dir()` and covers.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "watchos", test))]
fn relocate_apple_container_path(
    path: &Path,
    docs_dir: Option<&Path>,
    data_dir: &Path,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    let (_old_root, rel) = split_apple_container(path)?;
    let data_root = split_apple_container(data_dir).map(|(root, _)| root);
    let docs_root = docs_dir.and_then(|dir| split_apple_container(dir).map(|(root, _)| root));
    let home_root = home_dir.and_then(|dir| split_apple_container(dir).map(|(root, _)| root));
    if data_root.is_none() && docs_root.is_none() && home_root.is_none() {
        return None;
    }
    let relocated = if let Some(docs) = docs_dir
        && let Ok(under_docs) = rel.strip_prefix("Documents")
    {
        if under_docs.as_os_str().is_empty() {
            docs.to_path_buf()
        } else {
            docs.join(under_docs)
        }
    } else {
        let target_root = data_root.or(home_root).or(docs_root)?;
        if rel.as_os_str().is_empty() {
            target_root
        } else {
            target_root.join(&rel)
        }
    };
    (relocated != path).then_some(relocated)
}

/// Relocate a persisted filesystem path after an iOS/tvOS/watchOS app update
/// changes the sandbox container UUID.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "watchos"))]
pub fn relocate_path(path: &Path) -> Option<PathBuf> {
    let data = dir();
    let docs = phone_music_dir();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    relocate_apple_container_path(path, docs.as_deref(), &data, home.as_deref())
}

#[cfg(not(any(target_os = "ios", target_os = "tvos", target_os = "watchos")))]
pub fn relocate_path(_path: &Path) -> Option<PathBuf> {
    None
}

/// Relocate a persisted `file:` URL after an iOS/tvOS/watchOS app update
/// changes the sandbox container UUID.
pub fn relocate_file_url(url: &str) -> Option<String> {
    if !url.starts_with("file:") {
        return None;
    }
    let path = bern::files::file_path(url)?;
    let relocated = relocate_path(&path)?;
    let new_url = bern::resources::file_url(&relocated);
    (new_url != url).then_some(new_url)
}

/// Relocate any persisted `file:` URLs inside `song` (`file`, `cover`,
/// `artwork`) to the current sandbox container. Returns `true` if modified.
pub fn relocate_song(song: &mut enji_protocol::enji::Song) -> bool {
    let mut changed = false;
    if let Some(new_file) = relocate_file_url(&song.file) {
        song.file = new_file;
        changed = true;
    }
    if let Some(new_cover) = relocate_file_url(&song.cover.url) {
        song.cover.url = new_cover;
        changed = true;
    }
    if let Some(new_artwork) = relocate_file_url(&song.artwork.url) {
        song.artwork.url = new_artwork;
        changed = true;
    }
    changed
}

pub fn forget_cookie() {
    let _ = fs::remove_file(cookie_path());
}

fn write_qr_png(text: &str, path: &PathBuf) -> Result<(), String> {
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|e| e.to_string())?;
    let modules = code.width();
    let colors = code.to_colors();
    let (scale, quiet) = (8, 4);
    let side = (modules + quiet * 2) * scale;
    let mut pixels = vec![255u8; side * side];
    for y in 0..modules {
        for x in 0..modules {
            if colors[y * modules + x] == qrcode::Color::Dark {
                for dy in 0..scale {
                    let row = ((y + quiet) * scale + dy) * side;
                    let from = row + (x + quiet) * scale;
                    pixels[from..from + scale].fill(0);
                }
            }
        }
    }
    fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("png.tmp");
    {
        let file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), side as u32, side as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&pixels).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

/// `text` as a QR code in a PNG, eight pixels a module with a quiet zone of
/// four; a new file each time, so the picture is never an old one.
pub fn qr_png(text: &str, serial: u64) -> Result<PathBuf, String> {
    fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    for old in fs::read_dir(dir()).into_iter().flatten().flatten() {
        if old.file_name().to_string_lossy().starts_with("qr-") {
            let _ = fs::remove_file(old.path());
        }
    }
    let path = dir().join(format!("qr-{serial}.png"));
    write_qr_png(text, &path)?;
    Ok(path)
}

/// QR code PNG for the LAN WebUI URL, kept separate from sign-in `qr-*.png`.
/// Uses a content-derived filename and atomic write so UI image loaders never
/// race against an in-place truncation or cache a stale URL's code.
pub fn web_ui_qr_png(text: &str) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let hash = hasher.finish();
    let filename = format!("webui-qr-{hash:016x}.png");
    let path = dir().join(&filename);
    if path.is_file() {
        return Ok(path);
    }
    fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    write_qr_png(text, &path)?;
    for old in fs::read_dir(dir()).into_iter().flatten().flatten() {
        let name = old.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("webui-qr") && name != filename {
            let _ = fs::remove_file(old.path());
        }
    }
    Ok(path)
}

/// The sign-in QR code made last, while there is one.
pub fn qr_file() -> Option<PathBuf> {
    fs::read_dir(dir())
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("qr-")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relocates_ios_documents_and_data_paths_across_container_uuids() {
        let old_uuid = "11111111-2222-3333-4444-555555555555";
        let new_uuid = "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE";
        let docs = PathBuf::from(format!("/var/mobile/Containers/Data/Application/{new_uuid}/Documents"));
        let data = PathBuf::from(format!(
            "/private/var/mobile/Containers/Data/Application/{new_uuid}/Library/Application Support/Enji"
        ));
        let home = PathBuf::from(format!("/var/mobile/Containers/Data/Application/{new_uuid}"));

        // Downloaded song in Documents/Downloads rebases onto docs_dir verbatim.
        let old_song = PathBuf::from(format!(
            "/private/var/mobile/Containers/Data/Application/{old_uuid}/Documents/Downloads/Artist - Song.flac"
        ));
        assert_eq!(
            relocate_apple_container_path(&old_song, Some(&docs), &data, Some(&home)),
            Some(docs.join("Downloads/Artist - Song.flac"))
        );

        // Library thumbnail in Library/Application Support rebases onto data_dir's container root.
        let old_thumb = PathBuf::from(format!(
            "/var/mobile/Containers/Data/Application/{old_uuid}/Library/Application Support/Enji/covers/thumbs/abc.jpg"
        ));
        assert_eq!(
            relocate_apple_container_path(&old_thumb, Some(&docs), &data, Some(&home)),
            Some(data.join("covers/thumbs/abc.jpg"))
        );

        // Already-current path is a no-op.
        let current_song = docs.join("Downloads/Artist - Song.flac");
        assert_eq!(relocate_apple_container_path(&current_song, Some(&docs), &data, Some(&home)), None);

        // Simulator container paths are also relocated.
        let sim_old = PathBuf::from(format!(
            "/Users/dev/Library/Developer/CoreSimulator/Devices/00000000-1111-2222-3333-444444444444/data/Containers/Data/Application/{old_uuid}/Documents/Downloads/a.mp3"
        ));
        assert_eq!(
            relocate_apple_container_path(&sim_old, Some(&docs), &data, Some(&home)),
            Some(docs.join("Downloads/a.mp3"))
        );

        // Non-sandbox desktop environment is a no-op.
        let desktop_data = PathBuf::from("/Users/dev/Library/Application Support/Enji");
        assert_eq!(relocate_apple_container_path(&old_song, None, &desktop_data, None), None);
    }
}
