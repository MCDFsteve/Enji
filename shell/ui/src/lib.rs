//! The shell of Enji Music: the window and its menus, a sidebar of pages
//! beside the chosen one over the player bar, or tabs and a small player on
//! a phone, and the playing song over everything. The core module (`enji`)
//! gives the player, the lists and the settings; For You, Charts and
//! Search come from their own modules, which can be switched off, and show
//! where the shell leaves room for them.

use bern::prelude::*;
use enji_protocol::enji::{self, CloseAction, Detail, Login, LowPowerMode};
use enji_shell_protocol::shell;
use enji_ui::*;

style! {
    accents {
        enji: "#FF0732",
    }

    motion {
        // A sheet's spring: quick to rise, settling with the faintest
        // overshoot.
        sheet: spring(period: 0.5, damping: 0.86),
        // Back from a beat's pulse: at once and without a bounce, as a
        // speaker's cone.
        beat: spring(period: 0.34, damping: 1.0),
    }

    transition {
        rise: slide(bottom, 16, smooth),
        // The playing page comes up from the bottom edge and goes back
        // down to it, whole.
        sheet: move(bottom, sheet),
    }

    Button.card {
        corner: 12,
        hover: scale(1.03, snappy) + shadow(14, y: 6, opacity: 0.18),
        pressed: scale(0.97, press),
        settle: jelly,
    }

    Button.row {
        corner: 8,
        hover: background(fill.subtle),
        pressed: scale(0.99, press),
        settle: snappy,
    }

    Button.lyric {
        corner: 12,
        hover: background(fill.subtle),
        pressed: scale(0.98, press),
        settle: jelly,
    }

    // The QR code on white, whatever the window's appearance, so phones read it.
    Stack.qr {
        background: color(light: "#FFFFFF", dark: "#FFFFFF"),
        corner: 22,
        shadow: shadow(18, y: 6, opacity: 0.14),
    }

    // The chosen page in the accent, not the system's selection color.
    SidebarItem {
        corner: 8,
        hover: scale(1.03, snappy),
        pressed: scale(0.94, press),
        settle: jelly,
        selected: fill(accent),
    }

    // The small player over the tabs: the song pressed in, nothing more.
    Button.bare {
        pressed: scale(0.97, press),
        settle: snappy,
    }

    // The search field on iOS: a capsule, as the system's own.
    #[target(ios)]
    Stack.search_field {
        background: color(light: "#EEEEF0", dark: "#1C1C1E"),
        corner: 20,
    }

    // Room around the field inside the capsule; Android's field draws its
    // own outline.
    Column.search_inset { padding_x: 14, padding_y: 9 }
    #[target(android)]
    Column.search_inset { padding_x: 0, padding_y: 0 }

    // The button over Android's tabs: round and raised, as the bar below.
    #[target(android)]
    IconButton.round {
        background: color(light: "#FFFFFF", dark: "#2B2930"),
        corner: 22,
        shadow: shadow(10, y: 3, opacity: 0.14),
    }

    // The playing page's top controls: top trailing on macOS / tablets (away
    // from macOS traffic lights), and top leading on Windows / Linux (away from
    // trailing window caption buttons). On iOS and Android tablets the
    // full-bleed playing sheet reaches under the status bar and top
    // multitasking/menu chrome, so the controls sit clearly below the system
    // bar rather than inside its non-interactive safe-area strip.
    Row.close_now { padding_x: 24, padding_y: 18 }
    #[target(windows)]
    Row.close_now { padding_x: 24, padding_y: 12 }
    #[target(linux)]
    Row.close_now { padding_x: 24, padding_y: 12 }
    #[target(ios)]
    Row.close_now { padding_x: 24, padding_y: 44 }
    #[target(android)]
    Row.close_now { padding_x: 24, padding_y: 44 }

    // Watch pages: room inside a round bezel on Wear OS, flush below the
    // status bar on Apple Watch's rectangular screen.
    Column.watch_page { padding_x: 14, padding_y: 22 }
    #[target(watchos)]
    Column.watch_page { padding_x: 6, padding_y: 4 }

    Column.watch_modal { padding_x: 16, padding_y: 24 }
    #[target(watchos)]
    Column.watch_modal { padding_x: 8, padding_y: 6 }

    Column.watch_inset { padding_x: 6 }
    #[target(watchos)]
    Column.watch_inset { padding_x: 0 }

    Column.watch_top_room { padding_y: 10 }
    #[target(watchos)]
    Column.watch_top_room { padding_y: 0 }

    Row.watch_row { padding_x: 10, padding_y: 8 }
    #[target(watchos)]
    Row.watch_row { padding_x: 6, padding_y: 5 }

    // The settings' cards, and the cover's place while nothing plays.
    Stack.card {
        background: fill.subtle,
        corner: 14,
    }
    Stack.placeholder {
        background: fill.subtle,
        corner: 8,
    }
    // The account's picture behind who it is, and its level on it.
    Stack.hero {
        corner: 20,
    }
    Stack.level {
        background: fill.subtle,
        corner: 8,
    }
    // What signing in brings, as small tags.
    Stack.tag {
        background: fill.subtle,
        corner: 16,
    }
    // Song VIP badges: accented when the account is not a member, muted when it is.
    Stack.vip {
        border: border(accent, width: 1),
        foreground: accent,
        corner: 4,
    }
    Stack.vip_muted {
        background: fill.subtle,
        foreground: text.secondary,
        corner: 4,
    }

    // Icons that say what something is, quieter than its words; and the
    // speaker of the playing song in the accent.
    Stack.quiet { foreground: text.secondary }
    Stack.tint { foreground: accent }

    // Floating Mini player styles.
    Stack.mini_btn_active {
        background: fill.subtle,
        corner: 5,
    }
    IconButton.mini_ctrl {
        corner: 6,
        foreground: icon.primary,
        hover: background(fill.subtle),
        pressed: scale(0.90, press),
        settle: snappy,
    }
    IconButton.mini_play_ring {
        corner: 15,
        foreground: icon.primary,
        border: border(control.border, width: 1.25),
        hover: background(fill.subtle) + border(accent, width: 1.25),
        pressed: scale(0.92, press),
        settle: snappy,
    }
    IconButton.mini_btn {
        corner: 5,
        foreground: icon.secondary,
        hover: background(fill.subtle) + foreground(icon.primary),
        pressed: scale(0.90, press),
        settle: snappy,
    }
    IconButton.mini_btn_on {
        corner: 5,
        foreground: accent,
        hover: background(fill.subtle) + foreground(accent),
        pressed: scale(0.90, press),
        settle: snappy,
    }
    IconButton.mini_close_btn {
        corner: 4,
        foreground: icon.secondary,
        hover: background(color(light: "#E02438", dark: "#D92438")) + foreground(on_accent),
        pressed: scale(0.90, press),
        settle: snappy,
    }
    IconButton.mini_win_btn {
        corner: 4,
        foreground: icon.secondary,
        hover: background(fill.subtle) + foreground(icon.primary),
        pressed: scale(0.90, press),
        settle: snappy,
    }
    Button.mini_row {
        corner: 0,
        hover: background(fill.subtle),
        pressed: scale(0.995, press),
        settle: snappy,
    }

    IconButton {
        hover: scale(1.08, snappy),
        pressed: scale(0.84, press),
        settle: jelly,
    }
}

#[bern::value]
pub enum Accent {
    #[label(tr! { "zh-Hans" => "臙脂", "en" => "Enji" })]
    Enji,
}

/// The pages of the window. The modules add For You, Charts and Search,
/// For You first, where the window opens.
#[bern::value(pages = "main")]
pub enum Page {
    #[label(tr! { "zh-Hans" => "我的歌单", "en" => "My Playlists" })]
    Library,
    #[label(tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" })]
    Local,
    #[label(tr! { "zh-Hans" => "播放记录", "en" => "History" })]
    History,
    #[label(tr! { "zh-Hans" => "设置", "en" => "Settings" })]
    Settings,
    /// A TV's tab for the playing song, which shows over the pages elsewhere.
    #[label(tr! { "zh-Hans" => "正在播放", "en" => "Now Playing" })]
    Playing,
}

#[bern::session]
pub struct ShellDraft {
    /// The page chosen in the sidebar or the tabs.
    pub page: Page,
}

#[component]
pub fn app(
    shell: shell::Client,
    app: enji::Client,
    windows: AppWindows,
    #[session] nav: ShellDraft,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        WindowSet(handle: AppWindows, primary: main, accent: Accent::Enji, appearance: app.appearance, font_family: app.ui_font) {
            MenuBar {
                CommandMenu(role: app) {
                    if app.default_keys.open_settings != "" {
                        CommandItem(id: menu_settings, label: tr! { "zh-Hans" => "设置…", "en" => "Settings…" }, shortcut: app.keys.open_settings) => shell.open_settings()
                    }
                }
                CommandMenu(label: tr! { "zh-Hans" => "播放控制", "en" => "Controls" }) {
                    CommandItem(id: menu_toggle, label: tr! { "zh-Hans" => "播放 / 暂停", "en" => "Play / Pause" }, shortcut: app.keys.play_pause) => app.toggle()
                    CommandItem(id: menu_previous, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }, shortcut: app.keys.previous_song) => app.previous_song()
                    CommandItem(id: menu_next, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }, shortcut: app.keys.next_song) => app.next_song()
                    Divider
                    CommandItem(id: menu_volume_up, label: tr! { "zh-Hans" => "提高音量", "en" => "Volume Up" }, shortcut: app.keys.volume_up) => app.step_volume(true)
                    CommandItem(id: menu_volume_down, label: tr! { "zh-Hans" => "降低音量", "en" => "Volume Down" }, shortcut: app.keys.volume_down) => app.step_volume(false)
                    CommandItem(id: menu_mute, label: tr! { "zh-Hans" => "静音", "en" => "Mute" }, shortcut: app.keys.mute, checked: app.volume < 1.0) => app.toggle_mute()
                    Divider
                    CommandItem(id: menu_mode, label: tr! { "zh-Hans" => "切换播放方式", "en" => "Next Play Mode" }, shortcut: app.keys.next_mode) => app.next_mode()
                    CommandItem(id: menu_like, label: tr! { "zh-Hans" => "喜欢 / 取消喜欢", "en" => "Like / Unlike" }, shortcut: app.keys.toggle_like, enabled: app.current_id != 0) => app.toggle_like()
                    if app.desktop_lyrics_supported || app.mini_window_supported {
                        Divider
                    }
                    if app.desktop_lyrics_supported {
                        CommandItem(id: menu_desktop_lyrics, label: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" }, shortcut: app.keys.desktop_lyrics, checked: app.desktop_lyrics) => app.set_desktop_lyrics(!app.desktop_lyrics)
                    }
                    if app.mini_window_supported {
                        CommandItem(id: menu_mini, label: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" }, shortcut: app.keys.mini_window, checked: app.mini_window) => app.toggle_mini_window()
                    }
                }
            }
            // Set to stay in the background, closing the window leaves
            // Enji playing here.
            StatusItem(shown: app.on_close == CloseAction::Background, image: "assets/tray.svg", label: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" }) {
                if app.mini_window_supported {
                    CommandItem(id: tray_mini, label: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" }, checked: app.mini_window) => app.toggle_mini_window()
                    Divider
                }
                CommandItem(id: tray_toggle, label: tr! { "zh-Hans" => "播放 / 暂停", "en" => "Play / Pause" }) => app.toggle()
                CommandItem(id: tray_previous, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
                CommandItem(id: tray_next, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
            }
            Window(
                id: main,
                title: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" },
                initial: open,
                chrome: unified,
                width: 1200,
                height: 780,
                min_width: 960,
                min_height: 700,
                persist_frame: true,
                keep_screen_on: if window.watch { false } else if window.tv { app.playing && nav.page == Page::Playing } else { app.playing && draft.now }
            ) {
                main_window(app: app, shell: shell)
            }
            Window(id: desktop_lyrics_settings, title: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" }, initial: closed, role: utility, overlay: "lyrics", width: 340, height: 520) {
                desktop_lyrics_window(app: app)
            }
            Window(
                id: mini,
                title: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" },
                initial: closed,
                chrome: borderless,
                width: 388,
                height: app.mini_height,
                min_width: 304,
                max_width: 640,
                min_height: 48,
                resizable: horizontal,
                always_on_top: true,
                snap_to_edges: app.mini_window_snap,
                skip_taskbar: true,
                backdrop: app.mini_backdrop,
                appearance: app.mini_appearance,
                persist_frame: true,
                hover_leave_delay: 0.14
            ) {
                if !window.tv && !window.watch {
                    mini_window(app: app)
                }
            }
            Window(
                id: mini_lyric,
                title: tr! { "zh-Hans" => "Mini 歌词", "en" => "Mini Lyrics" },
                chrome: borderless,
                attach_to: mini,
                attach_edge: top,
                attach_gap: 3,
                attach_inset: 2,
                height: 28,
                pass_through: true,
                no_activate: true,
                backdrop: app.mini_backdrop,
                appearance: app.mini_appearance,
                shown: window.hovered
            ) {
                if !window.tv && !window.watch {
                    mini_lyric_strip(app: app)
                }
            }
            Window(
                id: mini_info,
                title: tr! { "zh-Hans" => "Mini 信息", "en" => "Mini Info" },
                chrome: borderless,
                attach_to: mini,
                attach_edge: bottom,
                attach_gap: 3,
                attach_inset: 2,
                height: 26,
                pass_through: true,
                no_activate: true,
                backdrop: app.mini_backdrop,
                appearance: app.mini_appearance,
                shown: window.hovered && !app.mini_volume_open && !app.mini_playlist_open
            ) {
                if !window.tv && !window.watch {
                    mini_info_strip(app: app)
                }
            }
        }
    }
}

#[component]
pub fn main_window(
    shell: shell::Client,
    app: enji::Client,
    #[session] nav: ShellDraft,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Stack(align: bottom, reduce_motion: app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
            // On hosts with a hardware keyboard but no menu bar, mount the
            // same user-configured shortcuts directly on the window.
            if window.keyboard && !window.menu_bar {
                Shortcut(key: app.keys.play_pause) => app.toggle()
                Shortcut(key: app.keys.previous_song) => app.previous_song()
                Shortcut(key: app.keys.next_song) => app.next_song()
                Shortcut(key: app.keys.volume_up) => app.step_volume(true)
                Shortcut(key: app.keys.volume_down) => app.step_volume(false)
                Shortcut(key: app.keys.mute) => app.toggle_mute()
                Shortcut(key: app.keys.next_mode) => app.next_mode()
                Shortcut(key: app.keys.toggle_like, enabled: app.current_id != 0) => app.toggle_like()
                if app.desktop_lyrics_supported {
                    Shortcut(key: app.keys.desktop_lyrics) => app.set_desktop_lyrics(!app.desktop_lyrics)
                }
                if app.mini_window_supported {
                    Shortcut(key: app.keys.mini_window) => app.toggle_mini_window()
                }
            }
            if window.tv {
                Shortcut(key: "space") => app.toggle()
            }
            // While a song plays, its cover blurred behind the whole window,
            // under the title bar too, washed so the pages stay easy to read;
            // hidden while the playing sheet covers the whole window.
            if let Some(song) = app.current {
                if app.backdrop && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) && (!draft.now || window.tv || window.watch) && (!window.watch || nav.page == Page::Playing) {
                    Stack(under_bars: true) {
                        Canvas(label: song.name) {
                            Shape(kind: rect, fill: surface.canvas)
                            Shape(kind: rect, fill_from: song.cover)
                        }
                        Image(source: song.cover, fit: cover, blur: 90)
                        Canvas(label: song.name) {
                            Shape(kind: rect, fill: surface.canvas, opacity: 0.6)
                        }
                    }
                }
            }
            // Tabs and a small player on a phone, a sidebar and a bar elsewhere.
            Adaptive(id: shell) {
                Layout(size: compact) { phone_shell(app: app) }
                // A phone on its side is wide but has no height to spare.
                Layout(size: expanded) {
                    if window.short {
                        phone_shell(app: app)
                    } else {
                        desktop_shell(app: app)
                    }
                }
                Layout(size: tv) { tv_shell(app: app) }
                Layout(size: watch) { watch_shell(app: app) }
            }
            // What modules show over the pages, such as search on a phone.
            Slot(id: overlays)
            // The page the condition shows moves in and out itself: the
            // layer is what appears, not something inside it.
            // Turning the phone changes what is in the layer, not the layer.
            if draft.now && !window.tv && !window.watch && (window.compact || window.short) {
                Stack(appear: sheet, disappear: sheet) {
                    if window.compact {
                        phone_now_playing(app: app)
                    } else {
                        side_now_playing(app: app)
                    }
                }
            }
            if draft.now && !window.short && !window.compact && !window.tv && !window.watch {
                Stack(under_bars: true, appear: sheet, disappear: sheet) {
                    now_playing(app: app)
                }
            }
            if app.login != Login::Out && app.login != Login::In {
                sign_in(app: app)
            }
            if !app.naming {
                if let Some(song) = app.adding {
                    playlist_chooser(app: app, song: song)
                }
            }
            if app.naming {
                naming_dialog(app: app)
            }
            if app.profile_edit_open && !window.tv && !window.watch {
                profile_edit_dialog(app: app)
            }
            if app.playlist_edit_open && !window.tv && !window.watch {
                playlist_edit_dialog(app: app)
            }
            if app.plugins_open {
                plugins_dialog(app: app)
            }
            if app.together_open {
                together_dialog(app: app)
            }
            if app.report_url != "" && !window.tv && !window.watch {
                report_dialog(app: app)
            }
            if let Some(list) = app.deleting {
                delete_dialog(app: app, list: list)
            }
            if app.delete_download_open {
                delete_download_dialog(app: app)
            }
            if app.update_modal_open {
                update_dialog(app: app)
            }
            if let Some(song) = app.matching {
                match_dialog(app: app, song: song)
            }
            if let Some(song) = app.plugin_action_song {
                if (app.plugin_action_player && app.has_player_actions) || (!app.plugin_action_player && app.has_track_actions) {
                    plugin_actions_dialog(app: app, song: song, player: app.plugin_action_player, token: app.plugin_action_token)
                }
            }
            if app.album_comments_open {
                album_comments_dialog(app: app)
            }
            if app.artist_picker_open {
                artist_picker_dialog(app: app)
            }
            if window.tv && draft.tv_web_ui_qr_open {
                tv_web_ui_qr_dialog(app: app)
            }
            if window.tv && draft.tv_sleep_timer_open {
                tv_sleep_timer_dialog(app: app)
            }
            // On a phone, over the small player and the tabs.
            if app.has_notice {
                Column(padding_x: if window.watch { 16 } else { 24 }, padding_y: if window.watch { 16 } else if window.compact || window.short && !window.tv { 124 } else { 24 }) {
                    Toast(content: app.notice, icon: "checkmark.circle.fill", key: app.notice_key)
                }
            }
            if app.has_error {
                Column(padding_x: if window.watch { 16 } else { 24 }, padding_y: if window.watch { 16 } else if window.compact || window.short && !window.tv { 124 } else { 24 }) {
                    Toast(content: app.error, key: app.error_key)
                }
            }
            if let Some(shortcut_notice) = app.shortcut_notice {
                Column(padding_x: if window.watch { 16 } else { 24 }, padding_y: if window.watch { 16 } else if window.compact || window.short && !window.tv { 124 } else { 24 }) {
                    Toast(content: shortcut_notice, key: app.shortcut_notice_key, duration: 3)
                }
            }
            // The native queue popover gives way to the chooser for its song.
            Watch(value: app.plugin_action_token) => draft.bar_queue_open.set(false)
            Watch(value: app.plugin_action_token) => draft.now_queue_open.set(false)
            // Navigating to an album or artist collapses the full-screen player sheet.
            Watch(value: app.detail_nav_tick) => draft.now.set(false)
            Watch(value: app.detail_nav_tick) => draft.now_queue_open.set(false)
            Watch(value: app.detail_nav_tick) => draft.bar_queue_open.set(false)
            // Roaming that started with the app plays on the playing page. A
            // watch also runs once as it appears, before that has happened.
            Watch(value: app.fm_opened) => draft.now.set(app.fm_opened > 0)
            // The application menu remains available when the main window is closed.
            if shell.settings_requested {
                Watch(value: true) => draft.now.set(false)
                Watch(value: true) => nav.page.set(Page::Settings)
                Watch(value: true) => shell.settings_opened()
            }
            // A page chosen in the sidebar shows instead of an open playlist;
            // the account's page opens its own playlist, if it has one.
            Watch(value: nav.page) => app.page_changed(nav.page == Page::Library)
            // Reset collapsible in-page filters when switching pages or dismissing popovers/dialogs.
            Watch(value: app.opened_scroll_key) => draft.playlist_filter_open.set(false)
            Watch(value: app.opened_scroll_key) => draft.playlist_filter_focus.set(0)
            Watch(value: app.opened_scroll_key) => draft.playlist_filter.set("")
            Watch(value: app.detail) => draft.playlist_filter_focus.set(0)
            Watch(value: nav.page) => draft.library_filter_open.set(false)
            Watch(value: nav.page) => draft.library_filter.set("")
            Watch(value: nav.page) => draft.local_filter_open.set(false)
            Watch(value: nav.page) => draft.local_filter.set("")
            Watch(value: nav.page) => draft.history_filter_open.set(false)
            Watch(value: nav.page) => draft.history_filter.set("")
            Watch(value: nav.page) => draft.fonts_filter_open.set(false)
            Watch(value: nav.page) => draft.fonts_filter.set("")
            Watch(value: nav.page) => draft.plugins_filter_open.set(false)
            Watch(value: nav.page) => draft.plugins_filter.set("")
            Watch(value: draft.bar_queue_open) => draft.queue_filter_open.set(false)
            Watch(value: draft.bar_queue_open) => draft.queue_filter.set("")
            Watch(value: draft.now_queue_open) => draft.queue_filter_open.set(false)
            Watch(value: draft.now_queue_open) => draft.queue_filter.set("")
            Watch(value: app.plugins_open) => draft.plugins_filter_open.set(false)
            Watch(value: app.plugins_open) => draft.plugins_filter.set("")
            if draft.bar_queue_open || draft.now_queue_open {
                Watch(value: true) => app.ensure_queue_covers()
            }
        }
    }
}

/// A sidebar of pages, the chosen one beside it over the player bar.
#[component]
pub fn desktop_shell(
    app: enji::Client,
    #[session] nav: ShellDraft,
) -> impl View {
    ui! {
        SplitView {
            Sidebar(id: pages, selection: nav.page, fallback: Page::Local, persist_width: true) {
                SidebarHeader(role: title) {
                    Row(gap: 8, align: center) {
                        Image(source: "assets/mark.png", width: 22, height: 22, label: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" })
                        Text(content: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" }, style: headline, bold: true)
                    }
                }
                Pages(slot: main)
                SidebarItem(value: Page::Local, label: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, icon: "music.note")
                SidebarItem(value: Page::History, label: tr! { "zh-Hans" => "播放记录", "en" => "History" }, icon: "clock.arrow.circlepath")
                SidebarItem(value: Page::Library, label: tr! { "zh-Hans" => "我的歌单", "en" => "My Playlists" }, icon: "music.note.list")
                SidebarItem(value: Page::Settings, label: tr! { "zh-Hans" => "设置", "en" => "Settings" }, icon: "gearshape", badge: app.update_badge)
                SidebarFooter {
                    if app.netease {
                        account(app: app)
                    }
                }
            }
            Detail(titled: false) {
                Stack {
                    match nav.page {
                        Page::Library => { page_view(app: app, page: Page::Library, active: nav.page == Page::Library) }
                        Page::Local => { page_view(app: app, page: Page::Local, active: nav.page == Page::Local) }
                        Page::History => { page_view(app: app, page: Page::History, active: nav.page == Page::History) }
                        Page::Settings => { page_view(app: app, page: Page::Settings, active: nav.page == Page::Settings) }
                        _ => { PageContent(slot: main, selected: nav.page) }
                    }
                }
                DetailFooter {
                    Divider
                    player_bar(app: app)
                }
            }
        }
    }
}

/// The pages in tabs, the playing song in a small player over them, and
/// what modules put at the top trailing corner, such as search.
#[component]
pub fn phone_shell(
    app: enji::Client,
    #[session] nav: ShellDraft,
) -> impl View {
    ui! {
        Stack(align: top_trailing) {
            Tabs(id: phone_tabs, selection: nav.page, fallback: Page::Library, bar: floating) {
                Pages(slot: main)
                Tab(value: Page::Library, label: tr! { "zh-Hans" => "我的", "en" => "Mine" }, icon: "music.note.list") {
                    page_view(app: app, page: Page::Library, active: nav.page == Page::Library)
                }
                Tab(value: Page::Settings, label: tr! { "zh-Hans" => "设置", "en" => "Settings" }, icon: "gearshape") {
                    page_view(app: app, page: Page::Settings, active: nav.page == Page::Settings)
                }
                TabAccessory {
                    mini_player(app: app)
                }
            }
            Column(padding_x: 16, padding_y: 12) {
                Slot(id: phone_actions)
            }
        }
    }
}

/// The pages in tabs for a remote: the playing song has its own tab, plus a
/// compact floating now-playing bar while browsing other tabs.
#[component]
pub fn tv_shell(
    app: enji::Client,
    #[session] nav: ShellDraft,
) -> impl View {
    ui! {
        Tabs(id: tv_tabs, selection: nav.page, fallback: Page::Library) {
            Pages(slot: main, all: true)
            Tab(value: Page::Library, label: tr! { "zh-Hans" => "我的", "en" => "Mine" }, icon: "music.note.list") {
                page_view(app: app, page: Page::Library, active: nav.page == Page::Library)
            }
            Tab(value: Page::Playing, label: tr! { "zh-Hans" => "正在播放", "en" => "Now Playing" }, icon: "play.fill") {
                tv_now_playing(app: app)
            }
            Tab(value: Page::Settings, label: tr! { "zh-Hans" => "设置", "en" => "Settings" }, icon: "gearshape") {
                page_view(app: app, page: Page::Settings, active: nav.page == Page::Settings)
            }
            TabAccessory(shown: nav.page != Page::Playing && app.current_id != 0) {
                if let Some(song) = app.current {
                    Row(gap: if window.short { 10 } else { 18 }, align: center) {
                        Button(id: tv_mini_open, label: tr! { "zh-Hans" => "正在播放：{name}", "en" => "Now playing: {name}"; name: song.name }, variant: bare, width: fill) {
                            Row(gap: if window.short { 10 } else { 16 }, align: center) {
                                Image(source: song.cover, width: if window.short { 40 } else { 52 }, height: if window.short { 40 } else { 52 }, fit: cover, corner: if window.short { 8 } else { 10 })
                                Column(gap: 2, align: leading) {
                                    if window.short {
                                        Text(content: song.name, style: subheadline, bold: true, lines: 1, font_family: app.track_font)
                                    } else {
                                        Text(content: song.name, style: headline, bold: true, lines: 1, font_family: app.track_font)
                                    }
                                    Text(content: song.artists, style: caption, emphasis: secondary, lines: 1, font_family: app.track_font)
                                }
                                Spacer
                            }
                        } => nav.page.set(Page::Playing)
                        if window.short {
                            if app.playing {
                                IconButton(id: tv_mini_pause_small, icon: "pause.fill", height: 40, font_size: 18, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                            } else {
                                IconButton(id: tv_mini_play_small, icon: "play.fill", height: 40, font_size: 18, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                            }
                            IconButton(id: tv_mini_next_small, icon: "forward.end.fill", height: 40, font_size: 18, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
                        } else {
                            if app.playing {
                                IconButton(id: tv_mini_pause, icon: "pause.fill", height: 56, font_size: 24, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                            } else {
                                IconButton(id: tv_mini_play, icon: "play.fill", height: 56, font_size: 24, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                            }
                            IconButton(id: tv_mini_next, icon: "forward.end.fill", height: 56, font_size: 24, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
                        }
                    }
                }
            }
        }
    }
}

/// The pages in tabs on a watch, with the playing song as its own screen and
/// a slim bar above the page button while browsing.
#[component]
pub fn watch_shell(
    app: enji::Client,
    #[session] nav: ShellDraft,
) -> impl View {
    ui! {
        Stack {
            Tabs(id: watch_tabs, selection: nav.page, fallback: Page::Library) {
                Pages(slot: main, all: true)
                Tab(value: Page::Library, label: tr! { "zh-Hans" => "我的", "en" => "Mine" }, icon: "music.note.list") {
                    page_view(app: app, page: Page::Library, active: nav.page == Page::Library)
                }
                Tab(value: Page::Playing, label: tr! { "zh-Hans" => "正在播放", "en" => "Now Playing" }, icon: "play.fill") {
                    watch_now_playing(app: app)
                }
                Tab(value: Page::Settings, label: tr! { "zh-Hans" => "设置", "en" => "Settings" }, icon: "gearshape") {
                    page_view(app: app, page: Page::Settings, active: nav.page == Page::Settings)
                }
                TabAccessory(shown: nav.page != Page::Playing && app.current_id != 0) {
                    if let Some(song) = app.current {
                        Row(gap: 6, align: center) {
                            Button(id: watch_mini_open, label: tr! { "zh-Hans" => "正在播放：{name}", "en" => "Now playing: {name}"; name: song.name }, variant: bare, width: fill) {
                                Row(gap: 6, align: center) {
                                    Image(source: song.cover, width: 22, height: 22, fit: cover, corner: 11)
                                    Text(content: song.name, style: caption, lines: 1, font_family: app.track_font)
                                    Spacer
                                }
                            } => nav.page.set(Page::Playing)
                            if app.playing {
                                IconButton(id: watch_mini_pause, icon: "pause.fill", font_size: 14, height: 28, prominence: plain, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                            } else {
                                IconButton(id: watch_mini_play, icon: "play.fill", font_size: 14, height: 28, prominence: plain, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                            }
                        }
                    }
                }
            }
            if app.fm_opened > 0 {
                Watch(value: app.fm_opened) => nav.page.set(Page::Playing)
            }
        }
    }
}

/// One of the core's pages, or the playlist opened from it; with NetEase
/// off, the local music in place of the account's page.
#[component]
pub fn page_view(app: enji::Client, page: Page, active: bool) -> impl View {
    ui! {
        if (page == Page::Library && app.detail_default_library && app.detail != Detail::Page)
            || (active && !app.detail_default_library && app.detail != Detail::Page && ((page == Page::Library && app.library_page_active) || (page != Page::Library && !app.library_page_active)))
        {
            detail_layer(app: app, detail: app.detail, active: active && !app.detail_overlay)
        } else {
            match page {
                Page::Library => {
                    if app.library_page_active
                        || app.default_playlist == 0
                        || (app.default_playlist > 0 && (!app.netease || app.login != Login::In))
                    {
                        if window.watch || window.compact || window.short && !window.tv {
                            mine_page(app: app, active: active && !app.detail_overlay)
                        } else {
                            library_page(app: app, active: active && !app.detail_overlay)
                        }
                    }
                }
                // A TV or watch has no folders to choose music from.
                Page::Local => {
                    if !window.tv && !window.watch {
                        local_page(app: app, active: active && !app.detail_overlay)
                    }
                }
                Page::History => { history_page(app: app, active: active && !app.detail_overlay) }
                Page::Settings => { settings_page(app: app, active: active && !app.detail_overlay) }
                _ => {}
            }
        }
    }
}

/// The switches of the optional modules, in the settings' features.
#[component]
pub fn module_switches(app: enji::Client, shell: shell::Client) -> impl View {
    ui! {
        if window.watch {
            watch_module_switches(app: app, shell: shell)
        } else {
            Column(gap: 0) {
                if build.modules.recommend && app.netease {
                    Column(padding_x: 16) { Divider }
                    Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                        Column(width: 22, align: center) {
                            Stack(variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "推荐", "en" => "For You" }, icon: "sparkles", display: icon, font_size: 15)
                            }
                        }
                        Text(content: tr! { "zh-Hans" => "推荐", "en" => "For You" })
                        Spacer
                        Switch(id: module_recommend, label: tr! { "zh-Hans" => "推荐", "en" => "For You" }, label_hidden: true, checked: shell.modules.recommend, style: switch) => shell.set_module("recommend", shell.modules.recommend)
                    }
                }
                if build.modules.charts && app.netease {
                    Column(padding_x: 16) { Divider }
                    Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                        Column(width: 22, align: center) {
                            Stack(variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "排行榜", "en" => "Charts" }, icon: "chart.bar", display: icon, font_size: 15)
                            }
                        }
                        Text(content: tr! { "zh-Hans" => "排行榜", "en" => "Charts" })
                        Spacer
                        Switch(id: module_charts, label: tr! { "zh-Hans" => "排行榜", "en" => "Charts" }, label_hidden: true, checked: shell.modules.charts, style: switch) => shell.set_module("charts", shell.modules.charts)
                    }
                }
                if build.modules.search {
                    Column(padding_x: 16) { Divider }
                    Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                        Column(width: 22, align: center) {
                            Stack(variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "搜索", "en" => "Search" }, icon: "magnifyingglass", display: icon, font_size: 15)
                            }
                        }
                        Text(content: tr! { "zh-Hans" => "搜索", "en" => "Search" })
                        Spacer
                        Switch(id: module_search, label: tr! { "zh-Hans" => "搜索", "en" => "Search" }, label_hidden: true, checked: shell.modules.search, style: switch) => shell.set_module("search", shell.modules.search)
                    }
                    if shell.modules.search && app.netease {
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "热搜榜", "en" => "Trending" }, icon: "list.bullet", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "热搜榜", "en" => "Trending" })
                            Spacer
                            Switch(id: hot_search, label: tr! { "zh-Hans" => "热搜榜", "en" => "Trending" }, label_hidden: true, checked: app.hot_search, style: switch) => app.set_hot_search(app.hot_search)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_module_switches(app: enji::Client, shell: shell::Client) -> impl View {
    ui! {
        Section {
            if build.modules.recommend && app.netease {
                Switch(id: module_recommend, label: tr! { "zh-Hans" => "推荐", "en" => "For You" }, checked: shell.modules.recommend, style: switch) => shell.set_module("recommend", shell.modules.recommend)
            }
            if build.modules.charts && app.netease {
                Switch(id: module_charts, label: tr! { "zh-Hans" => "排行榜", "en" => "Charts" }, checked: shell.modules.charts, style: switch) => shell.set_module("charts", shell.modules.charts)
            }
            if build.modules.search {
                Switch(id: module_search, label: tr! { "zh-Hans" => "搜索", "en" => "Search" }, checked: shell.modules.search, style: switch) => shell.set_module("search", shell.modules.search)
                if shell.modules.search && app.netease {
                    Switch(id: hot_search, label: tr! { "zh-Hans" => "热搜榜", "en" => "Trending" }, checked: app.hot_search, style: switch) => app.set_hot_search(app.hot_search)
                }
            }
        }
    }
}
