//! Keyboard shortcuts (「设置 › 快捷键」): every action's keys, kept in
//! `settings.json` under `"shortcuts"`, each pressed differently from every
//! other action's. Keys already held by another action are refused with a
//! localized toast notice naming the holder.

use bern::CommandError;
use enji_protocol::enji::{KeyAction, KeyBindings, ShortcutNotice, State};
use serde_json::{Map, Value};

/// Each action, its key name in `settings.json`, and its default shortcut in
/// Bern's canonical form (`cmd+left`, `space`).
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

/// Every action's default shortcut.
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

/// Validate and normalize a shortcut string; blank clears the binding.
pub(crate) fn normalize(keys: &str) -> Result<String, CommandError> {
    if keys.trim().is_empty() {
        Ok(String::new())
    } else {
        bern::shortcut::parse_shortcut(keys)
            .map_err(|message| CommandError::new("invalid_shortcut", message))
    }
}

/// Load saved shortcut overrides over the defaults. Invalid saved values fall
/// back to their defaults; empty strings explicitly keep the action unbound.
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

/// Serialize only bindings that differ from their defaults so future default
/// changes apply cleanly to untouched actions.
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

/// Format a shortcut the way this platform displays it: `⌘←`, `⇧⌘M`, `␣` on
/// Apple systems; `Ctrl+Left`, `Ctrl+Shift+M`, `Space` elsewhere.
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

/// The other available action that already owns `keys`, if any.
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

fn push_notice(state: &mut State, notice: ShortcutNotice) {
    state.shortcut_notice = Some(notice);
    state.shortcut_notice_key += 1;
    state.has_notice = false;
    state.has_error = false;
}

/// Update `action` to `keys` (already normalized or blank). Returns `true`
/// when `state.keys` changed and should be persisted to `settings.json`.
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

/// Restore a single action to its default shortcut, still guarding against
/// conflicts if another action was bound to that default key.
pub(crate) fn reset_one(state: &mut State, action: KeyAction) -> bool {
    let default = keys_of(&state.default_keys, &action).clone();
    apply_change(state, action, default)
}

/// Restore every shortcut to its default and notify the user.
pub(crate) fn reset_all(state: &mut State) {
    let default = defaults();
    state.keys = default.clone();
    state.default_keys = default;
    state.keys_changed = false;
    push_notice(state, ShortcutNotice::Reset);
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
                assert_eq!(
                    normal, *raw,
                    "default for {action:?} should already be canonical"
                );
                for (other, _, other_raw) in &ACTIONS[..i] {
                    assert!(
                        !bern::shortcut::same_keys(raw, other_raw, apple),
                        "default shortcut conflict between {action:?} ({raw}) and {other:?} ({other_raw}) with apple={apple}"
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

        let restored = load(&saved);
        assert_eq!(restored, custom);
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
        assert_eq!(display_for("cmd+left", true), "⌘←");
        assert_eq!(display_for("cmd+left", false), "Ctrl+←");
    }
}
