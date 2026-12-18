//! Custom and system font persistence, registration, import, and option list assembly.

use crate::store;
use enji_protocol::enji::{CustomFont, FontOption};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

/// Whether a filename stored in `settings.json` is a safe single path segment.
fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

/// Deduplicate family names case-insensitively while preserving first-seen order.
fn clean_families(raw: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for name in raw {
        let trimmed = name.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Parse persisted `custom_fonts` entries from `settings.json`.
pub(super) fn load_custom_fonts(saved: &Value) -> Vec<CustomFont> {
    let Some(list) = saved["custom_fonts"].as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen_files = HashSet::new();
    for item in list {
        let Some(file) = item["file"].as_str().map(str::trim) else {
            continue;
        };
        if !is_safe_file_name(file) || !seen_files.insert(file.to_string()) {
            continue;
        }
        let mut families: Vec<String> = item["families"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if families.is_empty()
            && let Some(family) = item["family"].as_str()
        {
            families.push(family.to_string());
        }
        let families = clean_families(families);
        let Some(primary) = families.first().cloned() else {
            continue;
        };
        out.push(CustomFont {
            file: file.to_string(),
            family: primary,
            families,
        });
    }
    out
}

/// Serialize `custom_fonts` for `settings.json` as `[{ file, families }]`.
pub(super) fn save_custom_fonts(fonts: &[CustomFont]) -> Value {
    Value::Array(
        fonts
            .iter()
            .filter(|f| is_safe_file_name(&f.file))
            .map(|f| {
                let families = if !f.families.is_empty() {
                    f.families.clone()
                } else if !f.family.trim().is_empty() {
                    vec![f.family.trim().to_string()]
                } else {
                    Vec::new()
                };
                json!({
                    "file": f.file,
                    "families": families,
                })
            })
            .collect(),
    )
}

/// Effective font family for the desktop lyrics overlay:
/// `lyric_font` if set, otherwise `ui_font` if set, otherwise platform default (`None`).
pub(super) fn effective_lyric_font(lyric_font: &str, ui_font: &str) -> Option<String> {
    let lyric = lyric_font.trim();
    if !lyric.is_empty() {
        return Some(lyric.to_string());
    }
    let ui = ui_font.trim();
    if !ui.is_empty() {
        return Some(ui.to_string());
    }
    None
}

/// Localized label for the empty (`""`) "Follow System" picker option.
pub(super) fn default_font_label() -> String {
    let lang = bern::platform::ui_language();
    if lang.trim().to_ascii_lowercase().starts_with("en") {
        "Follow System".into()
    } else {
        "跟随系统".into()
    }
}

/// Assemble the deduplicated `font_options` list:
/// 1. `"Follow System"` (`family: ""`)
/// 2. User-imported custom font families (pinned near top for instant discovery)
/// 3. Any currently selected non-empty family missing from custom/system lists
/// 4. System-installed font families (sorted)
pub(super) fn build_options(
    custom: &[CustomFont],
    system: &[String],
    selected: &[&str],
) -> Vec<FontOption> {
    let mut out = Vec::with_capacity(1 + custom.len() + system.len());
    out.push(FontOption {
        family: String::new(),
        label: default_font_label(),
    });
    let mut seen = HashSet::new();
    seen.insert(String::new());

    for font in custom {
        let iter: Vec<&str> = if font.families.is_empty() {
            vec![font.family.as_str()]
        } else {
            font.families.iter().map(String::as_str).collect()
        };
        for family in iter {
            let trimmed = family.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
                out.push(FontOption {
                    family: trimmed.to_string(),
                    label: trimmed.to_string(),
                });
            }
        }
    }

    let system_set: HashSet<String> = system
        .iter()
        .map(|f| f.trim().to_lowercase())
        .filter(|f| !f.is_empty())
        .collect();
    for &chosen in selected {
        let trimmed = chosen.trim();
        let key = trimmed.to_lowercase();
        if !trimmed.is_empty() && !system_set.contains(&key) && seen.insert(key) {
            out.push(FontOption {
                family: trimmed.to_string(),
                label: trimmed.to_string(),
            });
        }
    }

    for family in system {
        let trimmed = family.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
            out.push(FontOption {
                family: trimmed.to_string(),
                label: trimmed.to_string(),
            });
        }
    }

    out
}

/// Startup result of registering saved custom fonts without enumerating system fonts.
pub(super) struct InitializedCustomFonts {
    pub fonts_available: bool,
    pub custom_fonts: Vec<CustomFont>,
    pub cleaned: bool,
}

/// Re-register persisted custom fonts from `<data_dir>/fonts/` on startup without
/// invoking expensive OS-wide font enumeration (such as DirectWrite on Windows).
pub(super) fn initialize_custom(saved_custom: &[CustomFont]) -> InitializedCustomFonts {
    if cfg!(any(target_os = "watchos", target_os = "tvos", target_arch = "wasm32")) {
        return InitializedCustomFonts {
            fonts_available: false,
            custom_fonts: Vec::new(),
            cleaned: !saved_custom.is_empty(),
        };
    }

    let dir = store::fonts_dir();
    let mut kept = Vec::new();
    let mut cleaned = false;
    let mut platform_unavailable = false;

    for saved in saved_custom {
        if !is_safe_file_name(&saved.file) {
            cleaned = true;
            continue;
        }
        let path = dir.join(&saved.file);
        if !path.is_file() {
            cleaned = true;
            continue;
        }
        match bern::platform::register_font(&path) {
            Ok(families) => {
                let families = clean_families(families);
                let final_families = if !families.is_empty() {
                    families
                } else if !saved.families.is_empty() {
                    saved.families.clone()
                } else {
                    vec![saved.family.clone()]
                };
                if let Some(primary) = final_families.first().cloned() {
                    if primary != saved.family || final_families != saved.families {
                        cleaned = true;
                    }
                    kept.push(CustomFont {
                        file: saved.file.clone(),
                        family: primary,
                        families: final_families,
                    });
                } else {
                    cleaned = true;
                }
            }
            Err(err) if err.code == "platform_unavailable" => {
                // Host has no font registration service; keep metadata intact without dropping files.
                platform_unavailable = true;
                kept.push(saved.clone());
            }
            Err(_) => {
                // Corrupt or unreadable font file: remove from list.
                cleaned = true;
            }
        }
    }

    InitializedCustomFonts {
        fonts_available: !platform_unavailable,
        custom_fonts: kept,
        cleaned,
    }
}

/// Enumerate system-installed font families lazily when the user opens font settings.
pub(super) fn load_system_fonts() -> (bool, Vec<String>) {
    if cfg!(any(target_os = "watchos", target_os = "tvos", target_arch = "wasm32")) {
        return (false, Vec::new());
    }
    match bern::platform::system_fonts() {
        Ok(list) => (
            true,
            clean_families(list.into_iter().map(|font| font.family)),
        ),
        Err(err) if err.code == "platform_unavailable" => (false, Vec::new()),
        Err(_) => (true, Vec::new()),
    }
}

fn sniff_extension(bytes: &[u8], original_ext: Option<&str>) -> Result<&'static str, String> {
    if let Some(ext) = original_ext {
        let lower = ext.to_ascii_lowercase();
        return match lower.as_str() {
            "ttf" => Ok("ttf"),
            "otf" => Ok("otf"),
            "ttc" => Ok("ttc"),
            "otc" => Ok("otc"),
            _ => Err("仅支持 .ttf、.otf、.ttc 字体文件".into()),
        };
    }
    if bytes.len() >= 4 {
        match &bytes[0..4] {
            b"OTTO" => return Ok("otf"),
            b"ttcf" => return Ok("ttc"),
            _ => {}
        }
    }
    Ok("ttf")
}

fn sanitize_stem(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
        if out.len() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "font".into()
    } else {
        trimmed.to_string()
    }
}

fn short_content_hash(bytes: &[u8]) -> String {
    let digest = Sha1::digest(bytes);
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

fn hashed_stem(raw_stem: &str, bytes: &[u8]) -> String {
    format!("{}-{}", sanitize_stem(raw_stem), short_content_hash(bytes))
}

fn unique_dest_path(dir: &Path, stem: &str, ext: &str) -> (String, PathBuf) {
    let first = format!("{stem}.{ext}");
    let first_path = dir.join(&first);
    if !first_path.exists() {
        return (first, first_path);
    }
    for n in 2u32..=10_000 {
        let candidate = format!("{stem}-{n}.{ext}");
        let path = dir.join(&candidate);
        if !path.exists() {
            return (candidate, path);
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let candidate = format!("{stem}-{nanos}.{ext}");
    let path = dir.join(&candidate);
    (candidate, path)
}

/// Read a picked font file (supporting `file://`, `content://` SAF URIs, and plain local paths),
/// validate it, persist it into `<data_dir>/fonts/`, and register it with the host process.
pub(super) fn import_font_file(
    url: &str,
    existing_custom: &[CustomFont],
) -> Result<CustomFont, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("未选择字体文件".into());
    }

    let bytes = match bern::files::read(trimmed) {
        Ok(bytes) => bytes,
        Err(err) if err.code == "invalid_url" => {
            fs::read(trimmed).map_err(|io| format!("读取字体文件失败：{io}"))?
        }
        Err(err) => return Err(format!("读取字体文件失败：{}", err.message)),
    };
    if bytes.is_empty() {
        return Err("字体文件为空".into());
    }

    let display_name = bern::files::name(trimmed).or_else(|| {
        Path::new(trimmed)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    });
    let original_ext = display_name
        .as_deref()
        .and_then(|n| Path::new(n).extension())
        .and_then(|e| e.to_str());
    let ext = sniff_extension(&bytes, original_ext)?;

    // Validate the font binary before touching the fonts directory.
    let parsed_families = bern::platform::font_families_from_bytes(&bytes);
    if parsed_families.is_empty() {
        return Err("无效的字体文件".into());
    }

    let raw_stem = display_name
        .as_deref()
        .and_then(|n| Path::new(n).file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| parsed_families.first().map(String::as_str))
        .unwrap_or("font");
    let stem = hashed_stem(raw_stem, &bytes);

    let dir = store::fonts_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建字体目录：{e}"))?;
    let (file_name, dest_path) = unique_dest_path(&dir, &stem, ext);

    // Unregister any existing custom font with the same primary family before
    // registering its replacement so OS font caches (Fontconfig/CoreText) do
    // not keep stale handles or collide on family registration.
    let incoming_primary_key = parsed_families
        .first()
        .map(|f| f.trim().to_lowercase())
        .unwrap_or_default();
    let mut replaced_paths: Vec<PathBuf> = Vec::new();
    if !incoming_primary_key.is_empty() {
        for existing in existing_custom {
            if is_safe_file_name(&existing.file)
                && existing.family.trim().to_lowercase() == incoming_primary_key
            {
                let old_path = dir.join(&existing.file);
                if old_path != dest_path && old_path.is_file() {
                    let _ = bern::platform::unregister_font(&old_path);
                    replaced_paths.push(old_path);
                }
            }
        }
    }
    if dest_path.exists() {
        let _ = bern::platform::unregister_font(&dest_path);
    }

    let restore_replaced = |paths: &[PathBuf]| {
        for old_path in paths {
            let _ = bern::platform::register_font(old_path);
        }
    };

    if let Err(e) = fs::write(&dest_path, &bytes) {
        restore_replaced(&replaced_paths);
        return Err(format!("保存字体文件失败：{e}"));
    }

    match bern::platform::register_font(&dest_path) {
        Ok(registered) => {
            let families = clean_families(if registered.is_empty() {
                parsed_families
            } else {
                registered
            });
            let Some(primary) = families.first().cloned() else {
                let _ = bern::platform::unregister_font(&dest_path);
                let _ = fs::remove_file(&dest_path);
                restore_replaced(&replaced_paths);
                return Err("未能解析字体名称".into());
            };
            Ok(CustomFont {
                file: file_name,
                family: primary,
                families,
            })
        }
        Err(err) => {
            let _ = bern::platform::unregister_font(&dest_path);
            let _ = fs::remove_file(&dest_path);
            restore_replaced(&replaced_paths);
            Err(format!("注册字体失败：{}", err.message))
        }
    }
}

/// Unregister and remove `<data_dir>/fonts/<file>` if safe and present.
pub(super) fn delete_font_file(file: &str) {
    if !is_safe_file_name(file) {
        return;
    }
    let path = store::fonts_dir().join(file);
    let _ = bern::platform::unregister_font(&path);
    let _ = fs::remove_file(&path);
}

/// Reset any of `ui_font`, `lyric_font`, `track_font` whose family belonged to
/// `removed_families` and is no longer provided by remaining custom or system fonts.
/// Returns `true` if `ui_font` or `lyric_font` changed (desktop overlay needs refresh).
pub(super) fn reset_removed_slots(
    ui_font: &mut String,
    lyric_font: &mut String,
    track_font: &mut String,
    removed_families: &[String],
    remaining_custom: &[CustomFont],
    system_fonts: &[String],
) -> bool {
    let removed_set: HashSet<String> = removed_families
        .iter()
        .map(|f| f.trim().to_lowercase())
        .filter(|f| !f.is_empty())
        .collect();
    if removed_set.is_empty() {
        return false;
    }

    let mut available = HashSet::new();
    for cf in remaining_custom {
        for f in &cf.families {
            let key = f.trim().to_lowercase();
            if !key.is_empty() {
                available.insert(key);
            }
        }
        let primary = cf.family.trim().to_lowercase();
        if !primary.is_empty() {
            available.insert(primary);
        }
    }
    for sf in system_fonts {
        let key = sf.trim().to_lowercase();
        if !key.is_empty() {
            available.insert(key);
        }
    }

    let mut overlay_changed = false;
    let mut maybe_reset = |slot: &mut String, affects_overlay: bool| {
        let key = slot.trim().to_lowercase();
        if !key.is_empty() && removed_set.contains(&key) && !available.contains(&key) {
            slot.clear();
            if affects_overlay {
                overlay_changed = true;
            }
        }
    };
    maybe_reset(ui_font, true);
    maybe_reset(lyric_font, true);
    maybe_reset(track_font, false);
    overlay_changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_fonts_roundtrip_and_reject_unsafe_paths() {
        let saved = json!({
            "custom_fonts": [
                { "file": "wenkai.ttf", "families": ["LXGW WenKai", "LXGW WenKai"] },
                { "file": "../escape.ttf", "families": ["Bad"] },
                { "file": "mono.otf", "family": "JetBrains Mono" },
                { "file": "wenkai.ttf", "families": ["Duplicate"] }
            ]
        });
        let loaded = load_custom_fonts(&saved);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].file, "wenkai.ttf");
        assert_eq!(loaded[0].family, "LXGW WenKai");
        assert_eq!(loaded[0].families, vec!["LXGW WenKai"]);
        assert_eq!(loaded[1].file, "mono.otf");
        assert_eq!(loaded[1].family, "JetBrains Mono");

        let re_saved = json!({ "custom_fonts": save_custom_fonts(&loaded) });
        assert_eq!(load_custom_fonts(&re_saved), loaded);
    }

    #[test]
    fn effective_lyric_font_falls_back_to_ui_font_then_none() {
        assert_eq!(
            effective_lyric_font("LXGW WenKai", "PingFang SC"),
            Some("LXGW WenKai".into())
        );
        assert_eq!(
            effective_lyric_font("", "PingFang SC"),
            Some("PingFang SC".into())
        );
        assert_eq!(effective_lyric_font("  ", ""), None);
    }

    #[test]
    fn build_options_pins_custom_and_keeps_missing_selected_and_deduplicates() {
        let custom = vec![CustomFont {
            file: "wenkai.ttf".into(),
            family: "LXGW WenKai".into(),
            families: vec!["LXGW WenKai".into()],
        }];
        let system = vec!["Arial".into(), "LXGW WenKai".into(), "PingFang SC".into()];
        let opts = build_options(&custom, &system, &["Missing Font", "PingFang SC"]);
        let families: Vec<&str> = opts.iter().map(|o| o.family.as_str()).collect();
        assert_eq!(
            families,
            vec!["", "LXGW WenKai", "Missing Font", "Arial", "PingFang SC"]
        );
    }

    #[test]
    fn reset_removed_slots_only_clears_unavailable_families() {
        let mut ui = "CustomA".to_string();
        let mut lyric = "SharedFont".to_string();
        let mut track = "CustomA".to_string();
        let removed = vec!["CustomA".to_string(), "SharedFont".to_string()];
        let system = vec!["SharedFont".to_string()];
        let overlay_changed =
            reset_removed_slots(&mut ui, &mut lyric, &mut track, &removed, &[], &system);
        assert!(overlay_changed);
        assert!(ui.is_empty());
        assert_eq!(lyric, "SharedFont");
        assert!(track.is_empty());
    }

    #[test]
    fn hashed_stem_distinguishes_different_font_payloads_with_same_filename() {
        let a = hashed_stem("test-font", b"font-bytes-v1");
        let b = hashed_stem("test-font", b"font-bytes-v2");
        assert!(a.starts_with("test-font-"));
        assert!(b.starts_with("test-font-"));
        assert_eq!(a.len(), "test-font-".len() + 8);
        assert_ne!(a, b);
    }

    #[test]
    fn startup_font_options_preserve_selected_system_fonts_before_enumeration() {
        let custom = vec![CustomFont {
            file: "wenkai.ttf".into(),
            family: "LXGW WenKai".into(),
            families: vec!["LXGW WenKai".into()],
        }];
        let before = build_options(&custom, &[], &["Segoe UI", "LXGW WenKai", "PingFang SC"]);
        let before_families: Vec<&str> = before.iter().map(|o| o.family.as_str()).collect();
        assert_eq!(before_families, vec!["", "LXGW WenKai", "Segoe UI", "PingFang SC"]);

        let after = build_options(
            &custom,
            &["Arial".into(), "PingFang SC".into(), "Segoe UI".into()],
            &["Segoe UI", "LXGW WenKai", "PingFang SC"],
        );
        let after_families: Vec<&str> = after.iter().map(|o| o.family.as_str()).collect();
        assert_eq!(after_families, vec!["", "LXGW WenKai", "Arial", "PingFang SC", "Segoe UI"]);
    }
}
