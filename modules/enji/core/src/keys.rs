//! Keyboard shortcuts (「设置 › 快捷键」): both in-app shortcuts (`"shortcuts"`)
//! and desktop system-wide global shortcuts (`"global_shortcuts"` /
//! `"global_shortcuts_enabled"`), persisted in `settings.json`.

use bern::CommandError;
use bern::global_shortcut::{self, Binding as OsBinding, RegisterError};
use enji_protocol::enji::{
    GlobalKeyAction, GlobalKeyBindings, KeyAction, KeyBindings, ShortcutNotice, State,
};
use serde_json::{Map, Value};

/// Each in-app action, its key name in `settings.json`, and its default shortcut
/// in Bern's canonical form (`cmd+left`, `space`).
const ACTIONS: &[(KeyAction, &str, &str)] = &[
    (KeyAction::PlayPause, "play_pause", "space"),
    (KeyAction::PreviousSong, "previous_song", "cmd+left"),
    (KeyAction::NextSong, "next_song", "cmd+right"),
    (KeyAction::VolumeUp, "volume_up", "cmd+up"),
    (KeyAction::VolumeDown, "volume_down", "cmd+down"),
    (KeyAction::Mute, "mute", "m"),
    (KeyAction::NextMode, "next_mode", "cmd+r"),
    (KeyAction::ToggleLike, "toggle_like", "cmd+l"),
    (KeyAction::DesktopLyrics, "desktop_lyrics", "cmd+shift+l"),
    (KeyAction::MiniWindow, "mini_window", "cmd+shift+m"),
    (KeyAction::LyricLarger, "lyric_larger", "cmd+="),
    (KeyAction::LyricSmaller, "lyric_smaller", "cmd+-"),
    (KeyAction::LyricReset, "lyric_reset", "cmd+0"),
];

/// Each background-friendly global action, its key name in `settings.json` /
/// OS binding ID, and its default dual-modifier shortcut.
const GLOBAL_ACTIONS: &[(GlobalKeyAction, &str, &str)] = &[
    (GlobalKeyAction::PlayPause, "play_pause", "cmd+alt+p"),
    (GlobalKeyAction::PreviousSong, "previous_song", "cmd+alt+left"),
    (GlobalKeyAction::NextSong, "next_song", "cmd+alt+right"),
    (GlobalKeyAction::VolumeUp, "volume_up", "cmd+alt+up"),
    (GlobalKeyAction::VolumeDown, "volume_down", "cmd+alt+down"),
    (GlobalKeyAction::Mute, "mute", "cmd+alt+m"),
    (GlobalKeyAction::NextMode, "next_mode", "cmd+alt+r"),
    (GlobalKeyAction::ToggleLike, "toggle_like", "cmd+alt+l"),
    (GlobalKeyAction::DesktopLyrics, "desktop_lyrics", "cmd+alt+d"),
    (GlobalKeyAction::MiniWindow, "mini_window", "cmd+alt+w"),
];

/// Whether this is an Apple system, where Command and Control are distinct keys.
const APPLE: bool = cfg!(any(target_os = "macos", target_os = "ios"));

fn keys_of<'a>(keys: &'a KeyBindings, action: &KeyAction) -> &'a String {
    match action {
        KeyAction::PlayPause => &keys.play_pause,
        KeyAction::PreviousSong => &keys.previous_song,
        KeyAction::NextSong => &keys.next_song,
        KeyAction::VolumeUp => &keys.volume_up,
        KeyAction::VolumeDown => &keys.volume_down,
        KeyAction::Mute => &keys.mute,
        KeyAction::NextMode => &keys.next_mode,
        KeyAction::ToggleLike => &keys.toggle_like,
        KeyAction::DesktopLyrics => &keys.desktop_lyrics,
        KeyAction::MiniWindow => &keys.mini_window,
        KeyAction::LyricLarger => &keys.lyric_larger,
        KeyAction::LyricSmaller => &keys.lyric_smaller,
        KeyAction::LyricReset => &keys.lyric_reset,
    }
}

fn keys_of_mut<'a>(keys: &'a mut KeyBindings, action: &KeyAction) -> &'a mut String {
    match action {
        KeyAction::PlayPause => &mut keys.play_pause,
        KeyAction::PreviousSong => &mut keys.previous_song,
        KeyAction::NextSong => &mut keys.next_song,
        KeyAction::VolumeUp => &mut keys.volume_up,
        KeyAction::VolumeDown => &mut keys.volume_down,
        KeyAction::Mute => &mut keys.mute,
        KeyAction::NextMode => &mut keys.next_mode,
        KeyAction::ToggleLike => &mut keys.toggle_like,
        KeyAction::DesktopLyrics => &mut keys.desktop_lyrics,
        KeyAction::MiniWindow => &mut keys.mini_window,
        KeyAction::LyricLarger => &mut keys.lyric_larger,
        KeyAction::LyricSmaller => &mut keys.lyric_smaller,
        KeyAction::LyricReset => &mut keys.lyric_reset,
    }
}

fn global_keys_of<'a>(keys: &'a GlobalKeyBindings, action: &GlobalKeyAction) -> &'a String {
    match action {
        GlobalKeyAction::PlayPause => &keys.play_pause,
        GlobalKeyAction::PreviousSong => &keys.previous_song,
        GlobalKeyAction::NextSong => &keys.next_song,
        GlobalKeyAction::VolumeUp => &keys.volume_up,
        GlobalKeyAction::VolumeDown => &keys.volume_down,
        GlobalKeyAction::Mute => &keys.mute,
        GlobalKeyAction::NextMode => &keys.next_mode,
        GlobalKeyAction::ToggleLike => &keys.toggle_like,
        GlobalKeyAction::DesktopLyrics => &keys.desktop_lyrics,
        GlobalKeyAction::MiniWindow => &keys.mini_window,
    }
}

fn global_keys_of_mut<'a>(
    keys: &'a mut GlobalKeyBindings,
    action: &GlobalKeyAction,
) -> &'a mut String {
    match action {
        GlobalKeyAction::PlayPause => &mut keys.play_pause,
        GlobalKeyAction::PreviousSong => &mut keys.previous_song,
        GlobalKeyAction::NextSong => &mut keys.next_song,
        GlobalKeyAction::VolumeUp => &mut keys.volume_up,
        GlobalKeyAction::VolumeDown => &mut keys.volume_down,
        GlobalKeyAction::Mute => &mut keys.mute,
        GlobalKeyAction::NextMode => &mut keys.next_mode,
        GlobalKeyAction::ToggleLike => &mut keys.toggle_like,
        GlobalKeyAction::DesktopLyrics => &mut keys.desktop_lyrics,
        GlobalKeyAction::MiniWindow => &mut keys.mini_window,
    }
}

pub(crate) fn global_id(action: &GlobalKeyAction) -> &'static str {
    GLOBAL_ACTIONS
        .iter()
        .find(|(each, ..)| each == action)
        .map_or("", |(_, name, _)| name)
}

pub(crate) fn action_from_global_id(id: &str) -> Option<GlobalKeyAction> {
    GLOBAL_ACTIONS
        .iter()
        .find(|(_, name, _)| *name == id)
        .map(|(action, ..)| action.clone())
}

/// Whether `action` is supported on this platform. Platform-static capabilities
/// are filtered out of conflict detection so unavailable actions never block
/// bindings on hosts that cannot mount them.
fn available(state: &State, action: &KeyAction) -> bool {
    match action {
        KeyAction::DesktopLyrics => state.desktop_lyrics_supported,
        KeyAction::MiniWindow => state.mini_window_supported,
        _ => true,
    }
}

fn global_available(state: &State, action: &GlobalKeyAction) -> bool {
    match action {
        GlobalKeyAction::DesktopLyrics => state.desktop_lyrics_supported,
        GlobalKeyAction::MiniWindow => state.mini_window_supported,
        _ => true,
    }
}

/// Every in-app action's default shortcut.
pub(crate) fn defaults() -> KeyBindings {
    let mut keys = KeyBindings {
        play_pause: String::new(),
        previous_song: String::new(),
        next_song: String::new(),
        volume_up: String::new(),
        volume_down: String::new(),
        mute: String::new(),
        next_mode: String::new(),
        toggle_like: String::new(),
        desktop_lyrics: String::new(),
        mini_window: String::new(),
        lyric_larger: String::new(),
        lyric_smaller: String::new(),
        lyric_reset: String::new(),
    };
    for (action, _, default) in ACTIONS {
        *keys_of_mut(&mut keys, action) = (*default).into();
    }
    keys
}

/// Every global action's default shortcut.
pub(crate) fn global_defaults() -> GlobalKeyBindings {
    let mut keys = GlobalKeyBindings {
        play_pause: String::new(),
        previous_song: String::new(),
        next_song: String::new(),
        volume_up: String::new(),
        volume_down: String::new(),
        mute: String::new(),
        next_mode: String::new(),
        toggle_like: String::new(),
        desktop_lyrics: String::new(),
        mini_window: String::new(),
    };
    for (action, _, default) in GLOBAL_ACTIONS {
        *global_keys_of_mut(&mut keys, action) = (*default).into();
    }
    keys
}

/// Validate and normalize a shortcut string; blank clears the binding.
pub(crate) fn normalize(keys: &str) -> Result<String, CommandError> {
    if keys.trim().is_empty() {
        Ok(String::new())
    } else {
        bern::shortcut::parse_shortcut(keys)
            .map_err(|message| CommandError::new("invalid_shortcut", message))
    }
}

/// Load saved in-app shortcut overrides over the defaults.
pub(crate) fn load(saved: &Value) -> KeyBindings {
    let mut keys = defaults();
    let Some(map) = saved.as_object() else {
        return keys;
    };
    for (action, name, _) in ACTIONS {
        let Some(raw) = map.get(*name).and_then(Value::as_str) else {
            continue;
        };
        if raw.trim().is_empty() {
            keys_of_mut(&mut keys, action).clear();
        } else if let Ok(normal) = bern::shortcut::parse_shortcut(raw) {
            *keys_of_mut(&mut keys, action) = normal;
        }
    }
    keys
}

/// Load saved global shortcut overrides over the defaults.
pub(crate) fn load_global(saved: &Value) -> GlobalKeyBindings {
    let mut keys = global_defaults();
    let Some(map) = saved.as_object() else {
        return keys;
    };
    for (action, name, _) in GLOBAL_ACTIONS {
        let Some(raw) = map.get(*name).and_then(Value::as_str) else {
            continue;
        };
        if raw.trim().is_empty() {
            global_keys_of_mut(&mut keys, action).clear();
        } else if let Ok(normal) = global_shortcut::parse_global_shortcut(raw) {
            *global_keys_of_mut(&mut keys, action) = normal;
        }
    }
    keys
}

/// Serialize only in-app bindings that differ from their defaults.
pub(crate) fn save(keys: &KeyBindings, default_keys: &KeyBindings) -> Value {
    let mut map = Map::new();
    for (action, name, _) in ACTIONS {
        let current = keys_of(keys, action);
        if current != keys_of(default_keys, action) {
            map.insert((*name).to_string(), Value::String(current.clone()));
        }
    }
    Value::Object(map)
}

/// Serialize only global bindings that differ from their defaults.
pub(crate) fn save_global(keys: &GlobalKeyBindings, default_keys: &GlobalKeyBindings) -> Value {
    let mut map = Map::new();
    for (action, name, _) in GLOBAL_ACTIONS {
        let current = global_keys_of(keys, action);
        if current != global_keys_of(default_keys, action) {
            map.insert((*name).to_string(), Value::String(current.clone()));
        }
    }
    Value::Object(map)
}

/// Format a shortcut the way this platform displays it: `⌘←`, `⌥⌘P`, `␣` on
/// Apple systems; `Ctrl+←`, `Ctrl+Alt+P`, `Space` elsewhere.
pub(crate) fn display(keys: &str) -> String {
    display_for(keys, APPLE)
}

fn display_for(keys: &str, apple: bool) -> String {
    let Ok(normal) = bern::shortcut::parse_shortcut(keys) else {
        return String::new();
    };
    let mut parts: Vec<&str> = normal.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    let named = |a: &'static str, other: &'static str| if apple { a } else { other };
    let shown = match key {
        "space" => named("␣", "Space").to_string(),
        "escape" => named("⎋", "Esc").to_string(),
        "return" => named("↩", "Enter").to_string(),
        "tab" => named("⇥", "Tab").to_string(),
        "delete" => named("⌫", "Backspace").to_string(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "home" => named("↖", "Home").to_string(),
        "end" => named("↘", "End").to_string(),
        "pageup" => named("⇞", "PgUp").to_string(),
        "pagedown" => named("⇟", "PgDn").to_string(),
        other => other.to_uppercase(),
    };
    if apple {
        let mut text = String::new();
        for (part, symbol) in [("ctrl", "⌃"), ("alt", "⌥"), ("shift", "⇧"), ("cmd", "⌘")] {
            if parts.contains(&part) {
                text.push_str(symbol);
            }
        }
        return text + &shown;
    }
    let mut words: Vec<String> = Vec::new();
    if parts.contains(&"cmd") || parts.contains(&"ctrl") {
        words.push("Ctrl".into());
    }
    if parts.contains(&"alt") {
        words.push("Alt".into());
    }
    if parts.contains(&"shift") {
        words.push("Shift".into());
    }
    words.push(shown);
    words.join("+")
}

/// The other available in-app action that already owns `keys`, if any.
fn holder(state: &State, keys: &str, action: &KeyAction, apple: bool) -> Option<KeyAction> {
    if keys.is_empty() {
        return None;
    }
    ACTIONS
        .iter()
        .map(|(other, ..)| other)
        .filter(|other| *other != action && available(state, other))
        .find(|other| bern::shortcut::same_keys(keys_of(&state.keys, other), keys, apple))
        .cloned()
}

/// The other available global action that already owns `keys`, if any.
fn global_holder(
    state: &State,
    keys: &str,
    action: &GlobalKeyAction,
    apple: bool,
) -> Option<GlobalKeyAction> {
    if keys.is_empty() {
        return None;
    }
    GLOBAL_ACTIONS
        .iter()
        .map(|(other, ..)| other)
        .filter(|other| *other != action && global_available(state, other))
        .find(|other| bern::shortcut::same_keys(global_keys_of(&state.global_keys, other), keys, apple))
        .cloned()
}

pub(crate) fn push_notice(state: &mut State, notice: ShortcutNotice) {
    state.shortcut_notice = Some(notice);
    state.shortcut_notice_key += 1;
    state.has_notice = false;
    state.has_error = false;
}

/// Update in-app `action` to `keys`. Returns `true` when `state.keys` changed
/// and should be persisted to `settings.json`.
pub(crate) fn apply_change(state: &mut State, action: KeyAction, keys: String) -> bool {
    let Ok(keys) = normalize(&keys) else {
        return false;
    };
    if *keys_of(&state.keys, &action) == keys {
        return false;
    }
    if let Some(other) = holder(state, &keys, &action, APPLE) {
        push_notice(
            state,
            ShortcutNotice::Taken {
                keys: display(&keys),
                action: other,
            },
        );
        return false;
    }
    *keys_of_mut(&mut state.keys, &action) = keys;
    state.keys_changed = state.keys != state.default_keys;
    true
}

/// Restore a single in-app action to its default shortcut.
pub(crate) fn reset_one(state: &mut State, action: KeyAction) -> bool {
    let default = keys_of(&state.default_keys, &action).clone();
    apply_change(state, action, default)
}

/// Restore every in-app shortcut to its default and notify the user.
pub(crate) fn reset_all(state: &mut State) {
    let default = defaults();
    state.keys = default.clone();
    state.default_keys = default;
    state.keys_changed = false;
    push_notice(state, ShortcutNotice::Reset);
}

/// Update global `action` to `keys` (must include at least one modifier unless
/// blank). Returns `true` when `state.global_keys` changed.
pub(crate) fn apply_global_change(
    state: &mut State,
    action: GlobalKeyAction,
    keys: String,
) -> bool {
    let Ok(keys) = normalize(&keys) else {
        return false;
    };
    if !keys.is_empty() && global_shortcut::parse_global_shortcut(&keys).is_err() {
        push_notice(state, ShortcutNotice::GlobalNeedsModifier);
        return false;
    }
    if *global_keys_of(&state.global_keys, &action) == keys {
        return false;
    }
    if let Some(other) = global_holder(state, &keys, &action, APPLE) {
        push_notice(
            state,
            ShortcutNotice::GlobalTaken {
                keys: display(&keys),
                action: other,
            },
        );
        return false;
    }
    *global_keys_of_mut(&mut state.global_keys, &action) = keys;
    state.global_keys_changed = state.global_keys != state.default_global_keys;
    true
}

/// Restore a single global action to its default shortcut.
pub(crate) fn reset_global_one(state: &mut State, action: GlobalKeyAction) -> bool {
    let default = global_keys_of(&state.default_global_keys, &action).clone();
    apply_global_change(state, action, default)
}

/// Restore every global shortcut to its default and notify the user.
pub(crate) fn reset_global_all(state: &mut State) {
    let default = global_defaults();
    state.global_keys = default.clone();
    state.default_global_keys = default;
    state.global_keys_changed = false;
    push_notice(state, ShortcutNotice::GlobalReset);
}

/// Collect active global bindings that should be registered with the OS.
pub(crate) fn os_bindings(state: &State) -> Vec<OsBinding> {
    if !state.global_shortcuts_supported || !state.global_shortcuts_enabled {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (action, name, _) in GLOBAL_ACTIONS {
        if !global_available(state, action) {
            continue;
        }
        if matches!(action, GlobalKeyAction::ToggleLike) && !state.netease {
            continue;
        }
        let keys = global_keys_of(&state.global_keys, action);
        if !keys.is_empty() {
            out.push(OsBinding {
                id: (*name).to_string(),
                keys: keys.clone(),
            });
        }
    }
    out
}

/// Synchronize Enji's global shortcuts with the operating system and wait for
/// the ones it refuses. Only for the worker thread: see
/// [`queue_os_global_shortcuts`] for the engine's.
pub(crate) fn sync_os_global_shortcuts(state: &State) -> Vec<RegisterError> {
    if !state.global_shortcuts_supported {
        return Vec::new();
    }
    let bindings = os_bindings(state);
    if bindings.is_empty() {
        global_shortcut::clear();
        Vec::new()
    } else {
        global_shortcut::set_bindings(&bindings)
    }
}

/// Hand Enji's global shortcuts to the operating system without waiting for
/// it, from the engine thread.
///
/// On macOS shortcuts are registered on the main thread and `set_bindings`
/// waits for it, while the main thread waits for the engine as the app
/// starts: calling it from `wake` hangs the launch. While suspended,
/// `set_bindings` only keeps the bindings and this engine's waker, and
/// resuming queues their registration.
pub(crate) fn queue_os_global_shortcuts(state: &State) {
    if state.global_shortcuts_supported {
        queue_os_bindings(&os_bindings(state));
    }
}

/// Unregister every global shortcut, without waiting either.
pub(crate) fn queue_clear_os_global_shortcuts() {
    queue_os_bindings(&[]);
}

fn queue_os_bindings(bindings: &[OsBinding]) {
    // Suspending queues the removal of what was registered before.
    global_shortcut::set_suspended(true);
    let _ = global_shortcut::set_bindings(bindings);
    global_shortcut::set_suspended(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shortcuts_are_valid_and_unique_on_all_platforms() {
        for apple in [true, false] {
            for (i, (action, _, raw)) in ACTIONS.iter().enumerate() {
                let normal = bern::shortcut::parse_shortcut(raw)
                    .unwrap_or_else(|e| panic!("invalid default for {action:?}: {e}"));
                assert_eq!(normal, *raw);
                for (other, _, other_raw) in &ACTIONS[..i] {
                    assert!(
                        !bern::shortcut::same_keys(raw, other_raw, apple),
                        "default shortcut conflict between {action:?} ({raw}) and {other:?} ({other_raw}) with apple={apple}"
                    );
                }
            }
            for (i, (action, _, raw)) in GLOBAL_ACTIONS.iter().enumerate() {
                let normal = global_shortcut::parse_global_shortcut(raw)
                    .unwrap_or_else(|e| panic!("invalid global default for {action:?}: {e}"));
                assert_eq!(normal, *raw);
                for (other, _, other_raw) in &GLOBAL_ACTIONS[..i] {
                    assert!(
                        !bern::shortcut::same_keys(raw, other_raw, apple),
                        "default global shortcut conflict between {action:?} ({raw}) and {other:?} ({other_raw}) with apple={apple}"
                    );
                }
            }
        }
    }

    #[test]
    fn save_and_load_persist_only_overrides_and_empty_clears() {
        let default_keys = defaults();
        let mut custom = default_keys.clone();
        custom.play_pause = "cmd+p".into();
        custom.mute.clear();

        let saved = save(&custom, &default_keys);
        let obj = saved.as_object().expect("shortcuts object");
        assert_eq!(obj.len(), 2);
        assert_eq!(obj.get("play_pause").and_then(Value::as_str), Some("cmd+p"));
        assert_eq!(obj.get("mute").and_then(Value::as_str), Some(""));
        assert_eq!(load(&saved), custom);

        let default_global = global_defaults();
        let mut custom_global = default_global.clone();
        custom_global.play_pause = "cmd+shift+p".into();
        custom_global.mini_window.clear();
        let saved_global = save_global(&custom_global, &default_global);
        assert_eq!(load_global(&saved_global), custom_global);
    }

    #[test]
    fn global_shortcut_rejects_bare_key_and_conflicts() {
        let mut state = crate::net::initial_state();
        state.desktop_lyrics_supported = true;
        state.mini_window_supported = true;

        assert!(!apply_global_change(
            &mut state,
            GlobalKeyAction::PlayPause,
            "space".into()
        ));
        assert_eq!(state.global_keys.play_pause, "cmd+alt+p");
        assert_eq!(
            state.shortcut_notice,
            Some(ShortcutNotice::GlobalNeedsModifier)
        );

        assert!(!apply_global_change(
            &mut state,
            GlobalKeyAction::NextSong,
            "cmd+alt+p".into()
        ));
        assert_eq!(state.global_keys.next_song, "cmd+alt+right");
        assert_eq!(
            state.shortcut_notice,
            Some(ShortcutNotice::GlobalTaken {
                keys: display("cmd+alt+p"),
                action: GlobalKeyAction::PlayPause,
            })
        );
    }

    /// A test's main thread never runs its queue, as the app's does not while
    /// it waits for the engine at launch: queueing must return all the same.
    #[cfg(target_os = "macos")]
    #[test]
    fn queueing_global_shortcuts_never_waits_for_the_main_thread() {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            queue_os_bindings(&[OsBinding {
                id: "play_pause".into(),
                keys: "cmd+alt+p".into(),
            }]);
            queue_clear_os_global_shortcuts();
            queue_clear_os_global_shortcuts();
            done.send(global_shortcut::is_suspended())
        });
        let suspended = finished
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("waited for the main thread");
        assert!(!suspended);
    }

    #[test]
    fn conflict_refuses_change_and_sets_localized_notice() {
        let mut state = crate::net::initial_state();
        state.desktop_lyrics_supported = true;
        state.mini_window_supported = true;

        let changed = apply_change(&mut state, KeyAction::NextSong, "space".into());
        assert!(!changed);
        assert_eq!(state.keys.next_song, "cmd+right");
        assert_eq!(
            state.shortcut_notice,
            Some(ShortcutNotice::Taken {
                keys: display("space"),
                action: KeyAction::PlayPause,
            })
        );
        assert_eq!(state.shortcut_notice_key, 1);
    }

    #[test]
    fn change_reset_one_and_reset_all_update_keys_changed() {
        let mut state = crate::net::initial_state();
        assert!(!state.keys_changed);

        assert!(apply_change(&mut state, KeyAction::PlayPause, "k".into()));
        assert_eq!(state.keys.play_pause, "k");
        assert!(state.keys_changed);

        assert!(reset_one(&mut state, KeyAction::PlayPause));
        assert_eq!(state.keys.play_pause, "space");
        assert!(!state.keys_changed);

        assert!(apply_change(&mut state, KeyAction::Mute, String::new()));
        assert_eq!(state.keys.mute, "");
        assert!(state.keys_changed);

        reset_all(&mut state);
        assert_eq!(state.keys, state.default_keys);
        assert!(!state.keys_changed);
        assert_eq!(state.shortcut_notice, Some(ShortcutNotice::Reset));
    }

    #[test]
    fn display_formats_apple_and_non_apple_shortcuts() {
        assert_eq!(display_for("space", true), "␣");
        assert_eq!(display_for("space", false), "Space");
        assert_eq!(display_for("cmd+shift+m", true), "⇧⌘M");
        assert_eq!(display_for("cmd+shift+m", false), "Ctrl+Shift+M");
        assert_eq!(display_for("cmd+alt+p", true), "⌥⌘P");
        assert_eq!(display_for("cmd+alt+p", false), "Ctrl+Alt+P");
    }
}
