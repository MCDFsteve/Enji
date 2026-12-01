//! Native compact always-on-top Mini player window for Enji Music.
//!
//! On Windows, a dedicated STA Win32 thread hosts a frameless Direct2D /
//! DirectWrite floating window with optional Acrylic glass backdrop, top
//! pull-out live lyrics styled after Enji's desktop lyrics settings, bottom
//! pull-out song info strip, inline volume control, and a 10-row scrollable
//! queue drawer with song title, artist, and duration.
//!
//! Other platforms compile with lightweight no-op stubs so multi-target builds
//! stay clean and zero platform dependencies leak outside `cfg(target_os = "windows")`.

pub mod layout;
#[cfg(target_os = "windows")]
mod render;
#[cfg(target_os = "windows")]
mod windows;

use enji_protocol::enji::{Appearance, DesktopLyricEffect, DesktopLyricStyle};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

/// A single track entry displayed in the Mini window's expanded queue drawer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MiniTrack {
    pub index: i64,
    pub name: String,
    pub artists: String,
    pub duration: String,
}

/// Persisted logical position and width of the Mini window's core bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MiniPlacement {
    /// Screen X coordinate (physical pixels) of the window's left edge.
    pub x: i32,
    /// Screen Y coordinate (physical pixels) of the core main bar's top edge.
    pub y: i32,
    /// Logical width (in 96-DPI DIPs) of the Mini window.
    pub width: i32,
}

/// Immutable UI snapshot pushed from Enji's worker thread to the Mini window.
#[derive(Clone, Debug, PartialEq)]
pub struct MiniSnapshot {
    pub title: String,
    pub artists: String,
    pub cover_path: Option<PathBuf>,
    pub lyric_now: String,
    pub playing: bool,
    pub has_song: bool,
    pub liked: bool,
    pub can_like: bool,
    pub volume: f64,
    pub queue: Vec<MiniTrack>,
    pub queue_at: i64,
    pub appearance: Appearance,
    pub blur: bool,
    pub lyric_effect: DesktopLyricEffect,
    pub desktop_style: DesktopLyricStyle,
    pub placement: Option<MiniPlacement>,
}

/// User actions emitted by the Mini window back to Enji's worker loop.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Clone, Debug)]
pub enum MiniAction {
    Previous,
    TogglePlay,
    Next,
    ToggleLike,
    SetVolume(f64),
    StepVolume(bool),
    ToggleMute,
    PlayQueued(i64),
    RestoreMain,
    HideMini,
    PlacementChanged(MiniPlacement),
}

type ActionCallback = Arc<dyn Fn(MiniAction) + Send + Sync>;

static SINK: OnceLock<Mutex<Option<ActionCallback>>> = OnceLock::new();

fn sink_cell() -> &'static Mutex<Option<ActionCallback>> {
    SINK.get_or_init(|| Mutex::new(None))
}

/// Register the worker callback that receives Mini window user interactions immediately.
pub fn set_action_sink(callback: impl Fn(MiniAction) + Send + Sync + 'static) {
    if let Ok(mut guard) = sink_cell().lock() {
        *guard = Some(Arc::new(callback));
    }
}

/// Dispatch an interaction from the platform window back to Enji's engine.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn emit(action: MiniAction) {
    let cb = sink_cell()
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    if let Some(cb) = cb {
        cb(action);
    }
}

/// Whether this host platform supports the native Mini window.
pub fn supported() -> bool {
    cfg!(target_os = "windows")
}

/// Pre-warm the background Win32 thread and Direct2D/DirectWrite factories at
/// startup so the first Mini window open is instantaneous.
pub fn warm_up() {
    #[cfg(target_os = "windows")]
    windows::warm_up();
}

/// Show or update the Mini window with the latest snapshot.
pub fn show(snapshot: MiniSnapshot) {
    #[cfg(target_os = "windows")]
    windows::show(snapshot);
    #[cfg(not(target_os = "windows"))]
    let _ = snapshot;
}

/// Hide the Mini window (keeping Enji running in the tray / background).
pub fn hide() {
    #[cfg(target_os = "windows")]
    windows::hide();
}

/// Tear down the Mini window thread cleanly on app exit.
pub fn shutdown() {
    #[cfg(target_os = "windows")]
    windows::shutdown();
}

fn placement_path() -> PathBuf {
    crate::store::dir().join("mini_window.json")
}

/// Load the last persisted Mini window placement, if valid.
pub fn load_placement() -> Option<MiniPlacement> {
    let text = fs::read_to_string(placement_path()).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    let x = val["x"].as_i64()? as i32;
    let y = val["y"].as_i64()? as i32;
    let width = (val["width"].as_i64()? as i32)
        .clamp(layout::MIN_WIDTH as i32, layout::MAX_WIDTH as i32);
    Some(MiniPlacement { x, y, width })
}

/// Persist the Mini window's core bar screen position and logical width.
pub fn save_placement(placement: MiniPlacement) {
    let _ = fs::create_dir_all(crate::store::dir());
    let data = json!({
        "x": placement.x,
        "y": placement.y,
        "width": placement.width.clamp(layout::MIN_WIDTH as i32, layout::MAX_WIDTH as i32),
    });
    let _ = fs::write(placement_path(), data.to_string());
}

/// Convert a `file://` URL (including Windows `file:///C:/...` and percent-encoded paths)
/// into a local `PathBuf`.
pub fn decode_file_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let stripped = if let Some(after_local) = rest.strip_prefix("localhost/") {
        after_local
    } else if rest.starts_with('/') && rest.as_bytes().get(2) == Some(&b':') {
        // Windows `file:///C:/...` -> `C:/...`
        &rest[1..]
    } else {
        rest
    };
    let decoded = percent_decode(stripped);
    let path = PathBuf::from(decoded);
    path.is_file().then_some(path)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
