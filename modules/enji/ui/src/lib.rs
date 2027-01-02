//! The interface of Enji's core: the player bar and the small player, the
//! playing song with its lyrics following the music, the lists of songs
//! and playlists, the account's pages, the local music, the history and
//! the settings. The shell places them; the modules use them for their
//! own pages.

use bern::prelude::*;
use enji_protocol::enji::{
    self, CopyKind, DesktopLyricValue, Detail, GlobalKeyAction, KeyAction, Login, LowPowerMode,
    LyricAlign, LyricLine, LyricSize, Panel, PlayMode, RuntimeLogEntry, RuntimeLogLevel, Source,
};

/// What a phone's own tab shows: its overview, or one of the lists it
/// leads to.
#[bern::value]
pub enum Shelf {
    #[label(tr! { "zh-Hans" => "我的", "en" => "Mine" })]
    Mine,
    #[label(tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" })]
    Local,
    #[label(tr! { "zh-Hans" => "播放记录", "en" => "History" })]
    History,
}

#[bern::value]
pub enum TvNowPanel {
    #[label(tr! { "zh-Hans" => "歌词", "en" => "Lyrics" })]
    Lyrics,
    #[label(tr! { "zh-Hans" => "播放列表", "en" => "Queue" })]
    Queue,
    #[label(tr! { "zh-Hans" => "评论", "en" => "Comments" })]
    Comments,
}

#[bern::value]
pub enum SettingsRoute {
    Playback,
    Lyrics,
    DesktopLyrics,
    LocalMusic,
    Appearance,
    Fonts,
    MiniWindow,
    Keys,
    Features,
    Plugins,
    WebUi,
    RuntimeLogs,
}

#[bern::session]
pub struct MiniDraft {
    /// Active queue index to scroll into view when the Mini playlist drawer opens.
    pub queue_pos: i64,
    /// Inline filter in the Mini window queue drawer.
    pub queue_filter_open: bool,
    pub queue_filter: String,
}

#[bern::session]
pub struct MainDraft {
    /// The playing song is shown over everything.
    pub now: bool,
    /// Close a queue popover when one of its songs opens a modal chooser.
    /// The window bar and the full player may both be mounted, so their
    /// presentation bindings must not be shared.
    pub bar_queue_open: bool,
    pub now_queue_open: bool,
    /// The lyric size and alignment popover in the full-screen player.
    pub lyric_display_open: bool,
    /// The sleep timer popover in the full-screen player.
    pub sleep_timer_open: bool,
    /// The sleep timer popover in Playback & Audio settings.
    pub sleep_timer_settings_open: bool,
    /// Custom minutes typed into the sleep timer popover.
    pub sleep_timer_custom: String,
    /// The lyric line the lyrics stand at.
    pub line: i64,
    /// The lyrics are being scrolled by hand.
    pub browsing: bool,
    /// On a phone, what its own tab shows.
    pub shelf: Shelf,
    /// Navigation stack for Settings subpages.
    pub settings_path: Vec<SettingsRoute>,
    /// A folder chosen to add to the local library.
    pub folder: MediaSource,
    /// A plugin package chosen to install.
    pub plugin_file: MediaSource,
    /// A custom font file chosen to import.
    pub font_file: MediaSource,
    /// A new playlist's name.
    pub new_name: String,
    /// Other words to find the NetEase song a local song is.
    pub match_words: String,
    /// An invitation pasted to listen together.
    pub together_link: String,
    /// Port edited for the embedded WebUI.
    pub web_ui_port: String,
    /// Optional custom Chinese IP edited for overseas playback (`realIP`).
    pub real_ip: String,
    /// Editing the signed-in account's profile.
    pub edit_nickname: String,
    pub edit_signature: String,
    pub edit_gender: i64,
    pub avatar_file: MediaSource,
    /// Editing the currently open owned playlist.
    pub edit_playlist_name: String,
    pub edit_playlist_desc: String,
    pub cover_file: MediaSource,
    /// Runtime log viewer filters and export target.
    pub log_keyword: String,
    #[initial(true)]
    pub log_auto_scroll: bool,
    pub log_export_path: String,
    /// Shows the compact runtime log view inside Watch settings.
    pub watch_logs_open: bool,
    /// Right-side panel shown on the TV Now Playing screen.
    pub tv_panel: TvNowPanel,
    /// Shows the LAN WebUI QR modal on TV for phone-assisted search/control.
    pub tv_web_ui_qr_open: bool,
    /// Shows the TV sleep timer preset modal from Now Playing.
    pub tv_sleep_timer_open: bool,
    /// Focused comment id on TV so comment rows are focusable and scrollable.
    pub tv_focused_comment: i64,
    /// Collapsible in-page search filters.
    pub playlist_filter_open: bool,
    /// Desktop `Cmd/Ctrl+F` focus slot for the always-visible playlist filter
    /// (`0`: initial unfocused mount; `1`/`2`: alternating `auto_focus` mounts).
    pub playlist_filter_focus: i64,
    pub playlist_filter: String,
    pub local_filter_open: bool,
    pub local_filter: String,
    pub history_filter_open: bool,
    pub history_filter: String,
    pub queue_filter_open: bool,
    pub queue_filter: String,
    pub library_filter_open: bool,
    pub library_filter: String,
    pub chooser_filter_open: bool,
    pub chooser_filter: String,
    pub artist_filter_open: bool,
    pub artist_filter: String,
    pub user_filter_open: bool,
    pub user_filter: String,
    pub fonts_filter_open: bool,
    pub fonts_filter: String,
    pub plugins_filter_open: bool,
    pub plugins_filter: String,
}

// MARK: - Sidebar

#[component]
pub fn account(app: enji::Client) -> impl View {
    ui! {
        if app.login == Login::In {
            Row(gap: if window.rail { 4 } else { 10 }, align: center) {
                if window.rail {
                    Button(id: sidebar_account_rail, label: app.nickname, variant: bare) {
                        Image(source: app.avatar, width: 30, height: 30, fit: cover, corner: 15)
                    } => app.open_account()
                } else {
                    Button(id: sidebar_account, label: app.nickname, variant: bare, width: fill) {
                        Row(gap: 10, align: center) {
                            Image(source: app.avatar, width: 30, height: 30, fit: cover, corner: 15)
                            Text(content: app.nickname, style: headline, lines: 1)
                            Spacer
                        }
                    } => app.open_account()
                }
                IconButton(id: sign_out, icon: "rectangle.portrait.and.arrow.right", prominence: plain, label: tr! { "zh-Hans" => "退出登录", "en" => "Sign Out" }) => app.sign_out()
            }
        } else if window.rail {
            IconButton(id: sign_in_rail, icon: "person.crop.circle", prominence: prominent, height: 48, font_size: 20, label: tr! { "zh-Hans" => "登录网易云音乐", "en" => "Sign In" }) => app.sign_in()
        } else {
            Button(id: sign_in, label: tr! { "zh-Hans" => "登录网易云音乐", "en" => "Sign In" }, icon: "person.crop.circle", prominence: prominent, width: fill) => app.sign_in()
        }
    }
}

/// Signing in with the NetEase app: the code on a white card, who scanned
/// it once someone has, and a fresh code once it has run out.
#[component]
pub fn sign_in(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_sign_in(app: app)
        } else {
            Modal(width: if window.tv { 720 } else if window.short { 640 } else { 380 }) {
                Stack(align: top_trailing) {
                    // On a phone on its side, the code beside the words.
                    if window.short && !window.tv {
                        Row(gap: 28, padding_x: 28, padding_y: 24, align: center) {
                            sign_in_picture(app: app)
                            Column(gap: 16, align: leading) {
                                Image(source: "assets/mark.png", width: 36, height: 36, label: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" })
                                Text(content: tr! { "zh-Hans" => "登录网易云音乐", "en" => "Sign In to NetEase Cloud Music" }, style: title3, bold: true)
                                sign_in_steps(app: app)
                            }
                        }
                    } else {
                        Row(padding_x: if window.compact { 20 } else { 32 }, padding_y: 32) {
                            Spacer
                            Column(gap: 20, align: center) {
                                Image(source: "assets/mark.png", width: 44, height: 44, label: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" })
                                Text(content: tr! { "zh-Hans" => "登录网易云音乐", "en" => "Sign In to NetEase Cloud Music" }, style: title2, bold: true)
                                sign_in_code(app: app)
                            }
                            Spacer
                        }
                    }
                    Column(padding: 14) {
                        IconButton(id: close_sign_in, icon: "xmark", prominence: plain, label: tr! { "zh-Hans" => "关闭", "en" => "Close" }) => app.cancel_sign_in()
                    }
                    Shortcut(key: "escape") => app.cancel_sign_in()
                }
            }
        }
    }
}

#[component]
pub fn watch_sign_in(app: enji::Client) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 8, variant: watch_modal, align: center) {
                    Text(content: tr! { "zh-Hans" => "扫码登录", "en" => "Sign In" }, style: headline, bold: true)
                    sign_in_picture(app: app)
                    sign_in_steps(app: app)
                    Button(id: close_sign_in, label: tr! { "zh-Hans" => "关闭", "en" => "Close" }, width: fill) => app.cancel_sign_in()
                }
            }
            Shortcut(key: "escape") => app.cancel_sign_in()
        }
    }
}

/// The QR code to scan with the NetEase app, and the steps to it: on a
/// phone, which cannot scan what it shows, saved to its photos for the app
/// to scan from the album.
#[component]
pub fn sign_in_code(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 20, align: center) {
            sign_in_picture(app: app)
            sign_in_steps(app: app)
        }
    }
}

/// The code, or who scanned it, on its white card.
#[component]
pub fn sign_in_picture(app: enji::Client) -> impl View {
    ui! {
        Stack(variant: qr, appearance: light) {
            Column(padding: if window.watch { 6 } else { 16 }) {
                match app.login {
                    Login::Waiting => {
                        Image(source: app.qr, width: if window.watch { 96 } else { 200 }, height: if window.watch { 96 } else { 200 }, label: tr! { "zh-Hans" => "登录二维码", "en" => "Sign-in code" }, appear: fade)
                    }
                    Login::Scanned => {
                        Column(gap: if window.watch { 4 } else { 10 }, width: if window.watch { 96 } else { 200 }, height: if window.watch { 96 } else { 200 }, align: center, appear: pop) {
                            Spacer
                            Image(source: app.scanner_avatar, width: if window.watch { 38 } else { 76 }, height: if window.watch { 38 } else { 76 }, fit: cover, corner: if window.watch { 19 } else { 38 })
                            if window.watch {
                                Text(content: app.scanner, style: caption, lines: 1)
                            } else {
                                Text(content: app.scanner, style: headline, lines: 1)
                            }
                            Text(content: tr! { "zh-Hans" => "在手机上确认登录", "en" => "Confirm on your phone" }, style: caption, emphasis: secondary)
                            Spacer
                        }
                    }
                    Login::Expired => {
                        Stack {
                            Image(source: app.qr, width: if window.watch { 96 } else { 200 }, height: if window.watch { 96 } else { 200 }, blur: 10)
                            Column(gap: 8, align: center) {
                                if window.watch {
                                    Text(content: tr! { "zh-Hans" => "二维码已失效", "en" => "The code has expired" }, style: caption)
                                } else {
                                    Text(content: tr! { "zh-Hans" => "二维码已失效", "en" => "The code has expired" }, style: headline)
                                }
                                if window.tv {
                                    Button(id: tv_refresh_code, label: tr! { "zh-Hans" => "刷新", "en" => "Refresh" }, icon: "arrow.clockwise", prominence: prominent, default_focus: true) => app.sign_in()
                                } else {
                                    Button(id: refresh_code, label: tr! { "zh-Hans" => "刷新", "en" => "Refresh" }, icon: "arrow.clockwise", prominence: prominent) => app.sign_in()
                                }
                            }
                        }
                    }
                    _ => {
                        Column(width: if window.watch { 96 } else { 200 }, height: if window.watch { 96 } else { 200 }, align: center) {
                            Spacer
                            Progress(label: tr! { "zh-Hans" => "正在获取二维码", "en" => "Getting the code" })
                            Spacer
                        }
                    }
                }
            }
        }
    }
}

/// How to scan the code.
#[component]
pub fn sign_in_steps(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 0) {
            if app.saves_code && !window.watch && !window.tv {
                Column(gap: 10, align: center) {
                    if app.code_saved {
                        Button(id: code_saved, label: tr! { "zh-Hans" => "已存到相册", "en" => "Saved to Photos" }, icon: "checkmark.circle", shape: capsule, height: 40, enabled: false) => app.save_sign_in_code()
                    } else {
                        Button(id: save_code, label: tr! { "zh-Hans" => "存到相册", "en" => "Save to Photos" }, icon: "arrow.down.circle", prominence: prominent, shape: capsule, height: 40, enabled: app.login == Login::Waiting) => app.save_sign_in_code()
                    }
                    if app.save_error != "" {
                        Text(content: app.save_error, style: footnote, color: status.error, lines: 2)
                    }
                    Text(content: tr! { "zh-Hans" => "在网易云音乐 App 里扫一扫，从相册选这张图", "en" => "In the NetEase Cloud Music app, tap Scan and pick this picture from your photos" }, style: footnote, emphasis: secondary, lines: 2)
                }
            } else if window.watch {
                Text(content: tr! { "zh-Hans" => "用手机网易云扫码", "en" => "Scan on your phone" }, style: caption, emphasis: secondary)
            } else {
                // Across the sheet, so the way to close it stays in its corner.
                Row(gap: 18, align: center) {
                    Spacer
                    Label(title: tr! { "zh-Hans" => "打开 App", "en" => "Open the app" }, icon: "iphone", style: caption)
                    Label(title: tr! { "zh-Hans" => "扫一扫", "en" => "Scan" }, icon: "qrcode.viewfinder", style: caption)
                    Label(title: tr! { "zh-Hans" => "确认登录", "en" => "Confirm" }, icon: "checkmark.circle", style: caption)
                    Spacer
                }
            }
        }
    }
}

/// The account's and device's playlists, with a way to make another.
#[component]
pub fn library_page(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        if window.tv {
            ScrollView(restore_key: "library") {
                Column(gap: if window.short { 22 } else { 36 }, padding_y: if window.short { 24 } else { 32 }) {
                    Watch(value: true) => app.ensure_playlists()
                    if app.netease && app.login == Login::In {
                        if let Some(liked) = app.liked_list {
                            Column(padding_x: if window.short { 40 } else { 80 }) {
                                liked_card(app: app, list: liked)
                            }
                        }
                        if app.has_created {
                            Column(gap: if window.short { 12 } else { 20 }, align: leading) {
                                Row(padding_x: if window.short { 40 } else { 80 }) {
                                    if window.short {
                                        Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Your Playlists" }, style: title3, bold: true)
                                    } else {
                                        Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Your Playlists" }, style: title2, bold: true)
                                    }
                                    Spacer
                                }
                                ScrollView(axis: horizontal, indicators: hidden, clip: false) {
                                    Row(gap: if window.short { 18 } else { 36 }, padding_x: if window.short { 40 } else { 80 }, padding_y: if window.short { 8 } else { 14 }) {
                                        ForEach(items: app.created, key: id, stagger: 0.03) |list| {
                                            Column(width: if window.short { 164 } else { 290 }) {
                                                playlist_card(app: app, list: list)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if app.has_collected {
                            Column(gap: if window.short { 12 } else { 20 }, align: leading) {
                                Row(padding_x: if window.short { 40 } else { 80 }) {
                                    if window.short {
                                        Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: title3, bold: true)
                                    } else {
                                        Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: title2, bold: true)
                                    }
                                    Spacer
                                }
                                ScrollView(axis: horizontal, indicators: hidden, clip: false) {
                                    Row(gap: if window.short { 18 } else { 36 }, padding_x: if window.short { 40 } else { 80 }, padding_y: if window.short { 8 } else { 14 }) {
                                        ForEach(items: app.collected, key: id, stagger: 0.03) |list| {
                                            Column(width: if window.short { 164 } else { 290 }) {
                                                playlist_card(app: app, list: list)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if app.has_collected_albums {
                            Column(gap: if window.short { 12 } else { 20 }, align: leading) {
                                Row(padding_x: if window.short { 40 } else { 80 }) {
                                    if window.short {
                                        Text(content: tr! { "zh-Hans" => "收藏的专辑", "en" => "Saved Albums" }, style: title3, bold: true)
                                    } else {
                                        Text(content: tr! { "zh-Hans" => "收藏的专辑", "en" => "Saved Albums" }, style: title2, bold: true)
                                    }
                                    Spacer
                                }
                                ScrollView(axis: horizontal, indicators: hidden, clip: false) {
                                    Row(gap: if window.short { 18 } else { 36 }, padding_x: if window.short { 40 } else { 80 }, padding_y: if window.short { 8 } else { 14 }) {
                                        ForEach(items: app.collected_albums, key: id, stagger: 0.03) |album| {
                                            Column(width: if window.short { 164 } else { 290 }) {
                                                album_card(app: app, album: album)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Column(gap: if window.short { 12 } else { 20 }, align: leading) {
                            Row(padding_x: if window.short { 40 } else { 80 }) {
                                if window.short {
                                    Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title3, bold: true)
                                } else {
                                    Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title2, bold: true)
                                }
                                Spacer
                            }
                            ScrollView(axis: horizontal, indicators: hidden, clip: false) {
                                Row(gap: if window.short { 18 } else { 36 }, padding_x: if window.short { 40 } else { 80 }, padding_y: if window.short { 8 } else { 14 }) {
                                    if let Some(liked) = app.local_liked_list {
                                        Column(width: if window.short { 164 } else { 290 }) {
                                            playlist_card(app: app, list: liked)
                                        }
                                    }
                                    ForEach(items: app.local_playlists, key: id, stagger: 0.03) |list| {
                                        Column(width: if window.short { 164 } else { 290 }) {
                                            playlist_card(app: app, list: list)
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        if let Some(liked) = app.local_liked_list {
                            Column(padding_x: if window.short { 40 } else { 80 }) {
                                liked_card(app: app, list: liked)
                            }
                        }
                        if app.has_local_playlists {
                            Column(gap: if window.short { 12 } else { 20 }, align: leading) {
                                Row(padding_x: if window.short { 40 } else { 80 }) {
                                    if window.short {
                                        Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title3, bold: true)
                                    } else {
                                        Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title2, bold: true)
                                    }
                                    Spacer
                                }
                                ScrollView(axis: horizontal, indicators: hidden, clip: false) {
                                    Row(gap: if window.short { 18 } else { 36 }, padding_x: if window.short { 40 } else { 80 }, padding_y: if window.short { 8 } else { 14 }) {
                                        ForEach(items: app.local_playlists, key: id, stagger: 0.03) |list| {
                                            Column(width: if window.short { 164 } else { 290 }) {
                                                playlist_card(app: app, list: list)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if app.netease {
                            Column(padding_x: if window.short { 40 } else { 80 }) {
                                sign_in_card(app: app)
                            }
                        }
                    }
                }
            }
        } else {
            ScrollView(restore_key: "library") {
                Column(gap: 20, padding: if window.compact { 18 } else { 32 }) {
                    Watch(value: true) => app.ensure_playlists()
                    Row(gap: 12, align: center) {
                        Text(content: tr! { "zh-Hans" => "我的歌单", "en" => "My Playlists" }, style: large_title)
                        Spacer
                        if !draft.library_filter_open {
                            IconButton(id: open_library_filter, icon: "magnifyingglass", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "筛选歌单", "en" => "Filter Playlists" }) => draft.library_filter_open.set(true)
                        }
                        Button(id: new_playlist, label: tr! { "zh-Hans" => "新建歌单", "en" => "New Playlist" }, icon: "plus", shape: capsule, height: 32) => app.begin_naming()
                    }
                    if draft.library_filter_open {
                        Row(gap: 8, align: center) {
                            Search(id: library_filter_input, value: draft.library_filter, prompt: tr! { "zh-Hans" => "筛选歌单", "en" => "Filter playlists" }, height: 36, font_size: 14, auto_focus: true)
                            IconButton(id: close_library_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.library_filter_open.set(false)
                        }
                    }
                    if draft.library_filter != "" {
                        library_filtered_results(app: app, compact: false)
                    } else if app.netease && app.login == Login::In {
                        // The songs it likes first, then the lists it made, then
                        // those it saved, then the saved albums, then local playlists.
                        if let Some(liked) = app.liked_list {
                            liked_card(app: app, list: liked)
                        }
                        if app.has_created {
                        Column(gap: 14, align: leading) {
                            Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Your Playlists" }, style: title3, bold: true)
                            Grid(min_width: 160, gap: 22, cell_ratio: 1, cell_extra: 58) {
                                ForEach(items: app.created, key: id, stagger: 0.03) |list| {
                                    playlist_card(app: app, list: list)
                                }
                            }
                        }
                        }
                        if app.has_collected {
                        Column(gap: 14, align: leading) {
                            Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: title3, bold: true)
                            Grid(min_width: 160, gap: 22, cell_ratio: 1, cell_extra: 58) {
                                ForEach(items: app.collected, key: id, stagger: 0.03) |list| {
                                    playlist_card(app: app, list: list)
                                }
                            }
                        }
                        }
                        if app.has_collected_albums {
                        Column(gap: 14, align: leading) {
                            Text(content: tr! { "zh-Hans" => "收藏的专辑", "en" => "Saved Albums" }, style: title3, bold: true)
                            Grid(min_width: 160, gap: 22, cell_ratio: 1, cell_extra: 58) {
                                ForEach(items: app.collected_albums, key: id, stagger: 0.03) |album| {
                                    album_card(app: app, album: album)
                                }
                            }
                        }
                        }
                        Column(gap: 14, align: leading) {
                            Row(gap: 10, align: center) {
                                Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title3, bold: true)
                                Spacer
                                Button(id: new_local_playlist, label: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }, icon: "plus", shape: capsule, height: 28) => app.begin_naming_local()
                            }
                            Grid(min_width: 160, gap: 22, cell_ratio: 1, cell_extra: 58) {
                                if let Some(liked) = app.local_liked_list {
                                    playlist_card(app: app, list: liked)
                                }
                                ForEach(items: app.local_playlists, key: id, stagger: 0.03) |list| {
                                    playlist_card(app: app, list: list)
                                }
                            }
                        }
                    } else {
                        if let Some(liked) = app.local_liked_list {
                            liked_card(app: app, list: liked)
                        }
                        if app.has_local_playlists {
                            Column(gap: 14, align: leading) {
                                Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title3, bold: true)
                                Grid(min_width: 160, gap: 22, cell_ratio: 1, cell_extra: 58) {
                                    ForEach(items: app.local_playlists, key: id, stagger: 0.03) |list| {
                                        playlist_card(app: app, list: list)
                                    }
                                }
                            }
                        }
                        if app.netease {
                            sign_in_card(app: app)
                        }
                    }
                    Shortcut(key: "cmd+f", enabled: active && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.library_filter_open.set(true)
                    Shortcut(key: "escape", enabled: active && draft.library_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.library_filter_open.set(false)
                    if !draft.library_filter_open {
                        Watch(value: true) => draft.library_filter.set("")
                    }
                }
            }
        }
    }
}

/// Filtered playlists and saved albums for desktop `library_page` and phone `mine_page`.
#[component]
pub fn library_filtered_results(
    app: enji::Client,
    compact: bool,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Query(id: library_filter_query, query: app.filter_library(draft.library_filter)) |res| {
            Column(gap: 12) {
                Row(align: center) {
                    Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                    Spacer
                }
                if res.matched > 0 {
                    Grid(min_width: if compact { 150 } else { 160 }, gap: if compact { 18 } else { 22 }, cell_ratio: 1, cell_extra: 58) {
                        if app.netease && app.login == Login::In {
                            if let Some(liked) = res.liked_list {
                                playlist_card(app: app, list: liked)
                            }
                            ForEach(items: res.created, key: id) |list| {
                                playlist_card(app: app, list: list)
                            }
                            ForEach(items: res.collected, key: id) |list| {
                                playlist_card(app: app, list: list)
                            }
                            ForEach(items: res.collected_albums, key: id) |album| {
                                album_card(app: app, album: album)
                            }
                        }
                        if let Some(liked) = res.local_liked_list {
                            playlist_card(app: app, list: liked)
                        }
                        ForEach(items: res.local_playlists, key: id) |list| {
                            playlist_card(app: app, list: list)
                        }
                    }
                } else {
                    Row {
                        Spacer
                        Column(gap: 10, padding_y: 40, align: center) {
                            Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                            Button(id: clear_library_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.library_filter.set("")
                        }
                        Spacer
                    }
                }
            }
        }
    }
}

/// A phone's own tab: the local music and the history at the top, the
/// account's playlists under them; each list opens in its place.
#[component]
pub fn mine_page(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        Stack {
            match draft.shelf {
                Shelf::Local => {
                    Stack(align: top_leading) {
                        local_page(app: app, active: active)
                        if !window.watch {
                            shelf_back()
                        }
                    }
                    Shortcut(key: "escape", enabled: active && !app.detail_overlay && !draft.local_filter_open) => draft.shelf.set(Shelf::Mine)
                }
                Shelf::History => {
                    Stack(align: top_leading) {
                        history_page(app: app, active: active)
                        if !window.watch {
                            shelf_back()
                        }
                    }
                    Shortcut(key: "escape", enabled: active && !app.detail_overlay && !draft.history_filter_open) => draft.shelf.set(Shelf::Mine)
                }
                Shelf::Mine => {
                    if window.watch {
                        watch_mine_page(app: app)
                    } else {
                        ScrollView(restore_key: "mine") {
                            Column(gap: 22, padding: 18) {
                                Watch(value: true) => app.ensure_local(false)
                                Watch(value: true) => app.ensure_playlists()
                                Text(content: tr! { "zh-Hans" => "我的", "en" => "Mine" }, style: large_title)
                                if app.netease && app.login == Login::In {
                                    Stack(variant: card) {
                                        Button(id: mine_account, label: tr! { "zh-Hans" => "账号：{name}", "en" => "Account: {name}"; name: app.nickname }, variant: row, width: fill) {
                                            Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                                                Image(source: app.avatar, width: 42, height: 42, fit: cover, corner: 21)
                                                Text(content: app.nickname, style: headline, bold: true, lines: 1)
                                                Spacer
                                                if app.accounts_count > 1 {
                                                    Stack(variant: tag) {
                                                        Column(padding_x: 8, padding_y: 3) {
                                                            Text(content: tr! { "zh-Hans" => "{count} 个账号", "en" => "{count} accounts"; count: app.accounts_count }, style: caption, emphasis: secondary, lines: 1)
                                                        }
                                                    }
                                                }
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "打开", "en" => "Open" }, icon: "chevron.right", display: icon, font_size: 13)
                                                }
                                            }
                                        } => app.open_account()
                                    }
                                }
                                Stack(variant: card) {
                                    Column(gap: 0) {
                                        Button(id: open_local, label: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, variant: row) {
                                            Row(gap: 12, padding_x: 16, padding_y: 13, align: center) {
                                                Column(width: 22, align: center) {
                                                    Stack(variant: tint) {
                                                        Label(title: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, icon: "music.note", display: icon, font_size: 16)
                                                    }
                                                }
                                                Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" })
                                                Spacer
                                                Text(content: tr! { "zh-Hans" => "{count} 首", "en" => "{count} songs"; count: app.local_count }, emphasis: secondary)
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "打开", "en" => "Open" }, icon: "chevron.right", display: icon, font_size: 13)
                                                }
                                            }
                                        } => draft.shelf.set(Shelf::Local)
                                        Column(padding_x: 16) { Divider }
                                        Button(id: open_history, label: tr! { "zh-Hans" => "播放记录", "en" => "History" }, variant: row) {
                                            Row(gap: 12, padding_x: 16, padding_y: 13, align: center) {
                                                Column(width: 22, align: center) {
                                                    Stack(variant: tint) {
                                                        Label(title: tr! { "zh-Hans" => "播放记录", "en" => "History" }, icon: "clock.arrow.circlepath", display: icon, font_size: 16)
                                                    }
                                                }
                                                Text(content: tr! { "zh-Hans" => "播放记录", "en" => "History" })
                                                Spacer
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "打开", "en" => "Open" }, icon: "chevron.right", display: icon, font_size: 13)
                                                }
                                            }
                                        } => draft.shelf.set(Shelf::History)
                                    }
                                }
                                Row(gap: 10, align: center) {
                                    Text(content: tr! { "zh-Hans" => "我的歌单", "en" => "My Playlists" }, style: title2, bold: true)
                                    Spacer
                                    if !window.tv && !draft.library_filter_open {
                                        IconButton(id: open_mine_library_filter, icon: "magnifyingglass", font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "筛选歌单", "en" => "Filter Playlists" }) => draft.library_filter_open.set(true)
                                    }
                                    if app.netease && app.login == Login::In {
                                        IconButton(id: new_playlist_phone, icon: "plus", font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "新建歌单", "en" => "New Playlist" }) => app.begin_naming()
                                    } else {
                                        IconButton(id: new_playlist_phone_local, icon: "plus", font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "新建歌单", "en" => "New Playlist" }) => app.begin_naming_local()
                                    }
                                }
                                if !window.tv && draft.library_filter_open {
                                    Row(gap: 8, align: center) {
                                        Search(id: mine_library_filter_input, value: draft.library_filter, prompt: tr! { "zh-Hans" => "筛选歌单", "en" => "Filter playlists" }, height: 36, font_size: 14, auto_focus: true)
                                        IconButton(id: close_mine_library_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.library_filter_open.set(false)
                                    }
                                }
                                if draft.library_filter != "" {
                                    library_filtered_results(app: app, compact: true)
                                } else if app.netease && app.login == Login::In {
                                    if let Some(liked) = app.liked_list {
                                        liked_card(app: app, list: liked)
                                    }
                                    if app.has_created {
                                        Column(gap: 14, align: leading) {
                                            Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Your Playlists" }, style: title3, bold: true)
                                            Grid(min_width: 150, gap: 18, cell_ratio: 1, cell_extra: if window.tv { 124 } else { 58 }) {
                                                ForEach(items: app.created, key: id, stagger: 0.03) |list| {
                                                    playlist_card(app: app, list: list)
                                                }
                                            }
                                        }
                                    }
                                    if app.has_collected {
                                        Column(gap: 14, align: leading) {
                                            Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: title3, bold: true)
                                            Grid(min_width: 150, gap: 18, cell_ratio: 1, cell_extra: if window.tv { 124 } else { 58 }) {
                                                ForEach(items: app.collected, key: id, stagger: 0.03) |list| {
                                                    playlist_card(app: app, list: list)
                                                }
                                            }
                                        }
                                    }
                                    if app.has_collected_albums {
                                        Column(gap: 14, align: leading) {
                                            Text(content: tr! { "zh-Hans" => "收藏的专辑", "en" => "Saved Albums" }, style: title3, bold: true)
                                            Grid(min_width: 150, gap: 18, cell_ratio: 1, cell_extra: if window.tv { 124 } else { 58 }) {
                                                ForEach(items: app.collected_albums, key: id, stagger: 0.03) |album| {
                                                    album_card(app: app, album: album)
                                                }
                                            }
                                        }
                                    }
                                    Column(gap: 14, align: leading) {
                                        Row(gap: 12, align: center) {
                                            Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title3, bold: true)
                                            Spacer
                                            IconButton(id: new_local_playlist_phone, icon: "plus", font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }) => app.begin_naming_local()
                                        }
                                        Grid(min_width: 150, gap: 18, cell_ratio: 1, cell_extra: if window.tv { 124 } else { 58 }) {
                                            if let Some(liked) = app.local_liked_list {
                                                playlist_card(app: app, list: liked)
                                            }
                                            ForEach(items: app.local_playlists, key: id, stagger: 0.03) |list| {
                                                playlist_card(app: app, list: list)
                                            }
                                        }
                                    }
                                } else {
                                    if let Some(liked) = app.local_liked_list {
                                        liked_card(app: app, list: liked)
                                    }
                                    if app.has_local_playlists {
                                        Column(gap: 14, align: leading) {
                                            Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: title3, bold: true)
                                            Grid(min_width: 150, gap: 18, cell_ratio: 1, cell_extra: if window.tv { 124 } else { 58 }) {
                                                ForEach(items: app.local_playlists, key: id, stagger: 0.03) |list| {
                                                    playlist_card(app: app, list: list)
                                                }
                                            }
                                        }
                                    }
                                    if app.netease {
                                        sign_in_card(app: app)
                                    }
                                }
                                if !window.tv {
                                    Shortcut(key: "cmd+f", enabled: active && !app.detail_overlay && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.library_filter_open.set(true)
                                    Shortcut(key: "escape", enabled: active && !app.detail_overlay && draft.library_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.library_filter_open.set(false)
                                }
                                if !draft.library_filter_open {
                                    Watch(value: true) => draft.library_filter.set("")
                                }
                            }
                        }
                    }
                }
            }
            Watch(value: draft.shelf) => draft.library_filter_open.set(false)
            Watch(value: draft.shelf) => draft.library_filter.set("")
            Watch(value: draft.shelf) => draft.local_filter_open.set(false)
            Watch(value: draft.shelf) => draft.local_filter.set("")
            Watch(value: draft.shelf) => draft.history_filter_open.set(false)
            Watch(value: draft.shelf) => draft.history_filter.set("")
        }
    }
}

#[component]
pub fn watch_mine_page(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        ScrollView(restore_key: "watch_mine") {
            Column(gap: 6, variant: watch_page) {
                Watch(value: true) => app.ensure_local(false)
                Watch(value: true) => app.ensure_playlists()
                Row(align: center) {
                    Spacer
                    Text(content: tr! { "zh-Hans" => "我的", "en" => "Mine" }, style: headline, bold: true)
                    Spacer
                }
                Button(id: open_local, label: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, variant: row, width: fill) {
                    Row(gap: 10, variant: watch_row, align: center) {
                        Stack(variant: tint) {
                            Label(title: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, icon: "music.note", display: icon, font_size: 16)
                        }
                        Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, style: callout, lines: 1)
                        Spacer
                        Text(content: tr! { "zh-Hans" => "{count}", "en" => "{count}"; count: app.local_count }, style: caption, emphasis: secondary)
                    }
                } => draft.shelf.set(Shelf::Local)
                Button(id: open_history, label: tr! { "zh-Hans" => "播放记录", "en" => "History" }, variant: row, width: fill) {
                    Row(gap: 10, variant: watch_row, align: center) {
                        Stack(variant: tint) {
                            Label(title: tr! { "zh-Hans" => "播放记录", "en" => "History" }, icon: "clock.arrow.circlepath", display: icon, font_size: 16)
                        }
                        Text(content: tr! { "zh-Hans" => "播放记录", "en" => "History" }, style: callout, lines: 1)
                        Spacer
                    }
                } => draft.shelf.set(Shelf::History)
                if app.netease {
                    if app.login == Login::In {
                        if let Some(liked) = app.liked_list {
                            watch_playlist_row(app: app, list: liked)
                        }
                        if app.has_created {
                            Column(padding_x: 4, padding_y: 2) {
                                Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Your Playlists" }, style: caption, emphasis: secondary)
                            }
                            ForEach(items: app.created, key: id) |list| {
                                watch_playlist_row(app: app, list: list)
                            }
                        }
                        if app.has_collected {
                            Column(padding_x: 4, padding_y: 2) {
                                Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: caption, emphasis: secondary)
                            }
                            ForEach(items: app.collected, key: id) |list| {
                                watch_playlist_row(app: app, list: list)
                            }
                        }
                        if app.has_collected_albums {
                            Column(padding_x: 4, padding_y: 2) {
                                Text(content: tr! { "zh-Hans" => "收藏的专辑", "en" => "Saved Albums" }, style: caption, emphasis: secondary)
                            }
                            ForEach(items: app.collected_albums, key: id) |album| {
                                watch_album_row(app: app, album: album)
                            }
                        }
                    } else {
                        Button(id: card_sign_in, label: tr! { "zh-Hans" => "扫码登录", "en" => "Sign In" }, icon: "qrcode", prominence: prominent, width: fill) => app.sign_in()
                    }
                }
                Column(padding_x: 4, padding_y: 2) {
                    Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: caption, emphasis: secondary)
                }
                if let Some(liked) = app.local_liked_list {
                    watch_playlist_row(app: app, list: liked)
                }
                ForEach(items: app.local_playlists, key: id) |list| {
                    watch_playlist_row(app: app, list: list)
                }
                Button(id: new_playlist_phone, label: tr! { "zh-Hans" => "新建歌单", "en" => "New Playlist" }, icon: "plus", width: fill) => app.begin_naming()
            }
        }
    }
}

/// A record sliding out of its sleeve, for a library with no music yet.
#[component]
pub fn sleeve_art() -> impl View {
    ui! {
        Stack(align: center) {
            // The record black in a dark window too, as records are.
            Stack(appearance: light) {
                Canvas(width: 220, height: 160, label: tr! { "zh-Hans" => "唱片", "en" => "Record" }) {
                    Shape(kind: ellipse, x: 92, y: 26, width: 108, height: 108, fill: text.primary, opacity: 0.92)
                    Shape(kind: ellipse, x: 103, y: 37, width: 86, height: 86, stroke: surface.canvas, stroke_width: 1, opacity: 0.16)
                    Shape(kind: ellipse, x: 114, y: 48, width: 64, height: 64, stroke: surface.canvas, stroke_width: 1, opacity: 0.12)
                    Shape(kind: ellipse, x: 130, y: 64, width: 32, height: 32, fill: accent)
                    Shape(kind: ellipse, x: 143, y: 77, width: 6, height: 6, fill: surface.canvas)
                }
            }
            // The sleeve in the accent, lit from the top, its title in white.
            Canvas(width: 220, height: 160) {
                Shape(kind: rounded, x: 28, y: 22, width: 116, height: 116, corner: 16, fill: accent)
                Shape(kind: rounded, x: 28, y: 22, width: 116, height: 116, corner: 16, fill: on_accent, opacity: 0.18, fade: down)
                Shape(kind: capsule, x: 44, y: 104, width: 54, height: 7, fill: on_accent, opacity: 0.8)
                Shape(kind: capsule, x: 44, y: 117, width: 34, height: 7, fill: on_accent, opacity: 0.5)
            }
        }
    }
}

/// A turntable at rest, its arm off the record, for a history with nothing
/// in it.
#[component]
pub fn turntable_art() -> impl View {
    ui! {
        Stack(align: center) {
            Canvas(width: 220, height: 160, label: tr! { "zh-Hans" => "唱机", "en" => "Turntable" }) {
                Shape(kind: rounded, x: 26, y: 16, width: 168, height: 128, corner: 20, fill: surface.raised)
                Shape(kind: rounded, x: 26, y: 16, width: 168, height: 128, corner: 20, stroke: control.border, stroke_width: 1)
                Shape(kind: ellipse, x: 162, y: 28, width: 18, height: 18, fill: fill.strong)
                Shape(kind: capsule, x: 168, y: 38, width: 6, height: 72, fill: text.secondary, opacity: 0.55)
                Shape(kind: rounded, x: 163, y: 104, width: 16, height: 20, corner: 4, fill: text.secondary, opacity: 0.7)
            }
            Stack(appearance: light) {
                Canvas(width: 220, height: 160) {
                    Shape(kind: ellipse, x: 40, y: 26, width: 108, height: 108, fill: text.primary, opacity: 0.92)
                    Shape(kind: ellipse, x: 51, y: 37, width: 86, height: 86, stroke: surface.canvas, stroke_width: 1, opacity: 0.16)
                    Shape(kind: ellipse, x: 62, y: 48, width: 64, height: 64, stroke: surface.canvas, stroke_width: 1, opacity: 0.12)
                    Shape(kind: ellipse, x: 78, y: 64, width: 32, height: 32, fill: accent)
                    Shape(kind: ellipse, x: 91, y: 77, width: 6, height: 6, fill: surface.canvas)
                }
            }
        }
    }
}

/// Covers fanned behind one another, the front one with a heart: what the
/// account brings.
#[component]
pub fn covers_art() -> impl View {
    ui! {
        Stack(align: center) {
            Canvas(width: 240, height: 150, label: tr! { "zh-Hans" => "歌单", "en" => "Playlists" }) {
                Shape(kind: rounded, x: 106, y: 6, width: 100, height: 100, corner: 16, fill: accent, opacity: 0.16)
                Shape(kind: rounded, x: 87, y: 13, width: 106, height: 106, corner: 17, fill: accent, opacity: 0.32)
                Shape(kind: rounded, x: 65, y: 20, width: 110, height: 110, corner: 18, fill: accent)
            }
            Stack(appearance: dark) {
                Label(title: tr! { "zh-Hans" => "喜欢的音乐", "en" => "Liked Songs" }, icon: "heart.fill", display: icon, font_size: 40)
            }
        }
    }
}

/// Signing in, offered where the account's playlists would be: what it
/// brings, and the way in.
#[component]
pub fn sign_in_card(app: enji::Client) -> impl View {
    ui! {
        Stack(variant: card) {
            Row(padding_x: 24, padding_y: 32) {
                Spacer
                Column(gap: 22, align: center) {
                    covers_art()
                    Text(content: tr! { "zh-Hans" => "登录网易云音乐", "en" => "Sign In to NetEase Cloud Music" }, style: title2, bold: true)
                    Flow(gap: 8, align: center) {
                        Stack(variant: tag) {
                            Row(gap: 6, padding_x: 12, padding_y: 7, align: center) {
                                Stack(variant: tint) {
                                    Label(title: tr! { "zh-Hans" => "我喜欢的音乐", "en" => "Liked Songs" }, icon: "heart.fill", display: icon, font_size: 13)
                                }
                                Text(content: tr! { "zh-Hans" => "我喜欢的音乐", "en" => "Liked Songs" }, style: subheadline)
                            }
                        }
                        Stack(variant: tag) {
                            Row(gap: 6, padding_x: 12, padding_y: 7, align: center) {
                                Stack(variant: tint) {
                                    Label(title: tr! { "zh-Hans" => "创建的歌单", "en" => "Your Playlists" }, icon: "music.note.list", display: icon, font_size: 13)
                                }
                                Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Your Playlists" }, style: subheadline)
                            }
                        }
                        Stack(variant: tag) {
                            Row(gap: 6, padding_x: 12, padding_y: 7, align: center) {
                                Stack(variant: tint) {
                                    Label(title: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, icon: "star.fill", display: icon, font_size: 13)
                                }
                                Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: subheadline)
                            }
                        }
                    }
                    if window.tv {
                        Button(id: tv_card_sign_in, label: tr! { "zh-Hans" => "登录", "en" => "Sign In" }, icon: "person.crop.circle", prominence: prominent, shape: capsule, height: if window.short { 46 } else { 64 }, default_focus: true) => app.sign_in()
                    } else {
                        Button(id: card_sign_in, label: tr! { "zh-Hans" => "登录", "en" => "Sign In" }, icon: "person.crop.circle", prominence: prominent, shape: capsule, height: 40) => app.sign_in()
                    }
                }
                Spacer
            }
        }
    }
}

/// The songs the account likes, wide above its other playlists.
#[component]
pub fn liked_card(app: enji::Client, list: enji::Playlist) -> impl View {
    ui! {
        Stack(variant: card) {
            Row(gap: 8, padding_x: 8, padding_y: 8, align: center) {
                Button(id: open_liked, label: list.name, variant: row) {
                    Row(gap: 18, padding_x: 8, padding_y: 8, align: center) {
                        if list.cover.url != "" {
                            if app.cover_glow && !window.tv && !window.watch && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                                Image(source: list.cover, width: 88, height: 88, fit: cover, corner: 12, glow: 1, glow_opacity: 0.3)
                            } else {
                                Image(source: list.cover, width: 88, height: 88, fit: cover, corner: 12)
                            }
                        } else {
                            Image(source: "assets/cover-place.png", width: 88, height: 88, fit: cover, corner: 12)
                        }
                        Column(gap: 6, align: leading) {
                            Row(gap: 8, align: center) {
                                Stack(variant: tint) {
                                    Label(title: list.name, icon: "heart.fill", display: icon, font_size: 18)
                                }
                                Text(content: tr! { "zh-Hans" => "我喜欢的音乐", "en" => "Liked Songs" }, style: title2, bold: true)
                            }
                            Text(content: list.detail, style: subheadline, emphasis: secondary)
                        }
                        Spacer
                    }
                } => app.show_playlist(list)
                IconButton(id: play_liked, icon: "play.fill", prominence: prominent, height: 48, font_size: 20, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.play_playlist(list.id)
                Column(width: 8) { Spacer }
            }
        }
    }
}

/// On a phone, the way back from a list of its own tab, over the list so
/// that it stays however far the list went.
#[component]
pub fn shelf_back(#[session] draft: MainDraft) -> impl View {
    ui! {
        Column(padding_x: 16, padding_y: 12) {
            IconButton(id: shelf_back, icon: "chevron.left", height: 44, font_size: 19, variant: round, label: tr! { "zh-Hans" => "返回", "en" => "Back" }) => draft.shelf.set(Shelf::Mine)
        }
    }
}

/// On a phone, the room for that way back above a list.
#[component]
pub fn shelf_room(#[session] draft: MainDraft) -> impl View {
    ui! {
        if window.watch {
            IconButton(id: watch_shelf_back, icon: "chevron.left", height: 32, font_size: 15, label: tr! { "zh-Hans" => "返回", "en" => "Back" }) => draft.shelf.set(Shelf::Mine)
        } else if window.compact || window.short && !window.tv {
            Column(height: 52) {
                Spacer
            }
        }
    }
}

/// The music in the local folders: how much there is, a way to play it
/// all and to add a folder, then its songs, the newest first.
#[component]
pub fn local_page(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        if window.watch {
            watch_local_page(app: app)
        } else {
            ScrollView(restore_key: "local") {
                Column(gap: 0, padding_x: if window.compact { 8 } else { 24 }, padding_y: if window.compact { 4 } else { 20 }) {
                    Watch(value: true) => app.ensure_local(true)
                    shelf_room()
                    Row(gap: 12, padding_x: 8, padding_y: 12, align: center) {
                        Column(gap: 6, align: leading) {
                            Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, style: large_title)
                            if app.has_local && app.local_hours > 0 {
                                Text(content: tr! { "zh-Hans" => "{count} 首 · {hours} 小时 {minutes} 分钟", "en" => "{count} songs · {hours} h {minutes} min"; count: app.local_count, hours: app.local_hours, minutes: app.local_minutes }, style: subheadline, emphasis: secondary)
                            } else if app.has_local {
                                Text(content: tr! { "zh-Hans" => "{count} 首 · {minutes} 分钟", "en" => "{count} songs · {minutes} min"; count: app.local_count, minutes: app.local_minutes }, style: subheadline, emphasis: secondary)
                            }
                        }
                        Spacer
                        if app.scanning && app.scan_total > 0 {
                            Progress(label: tr! { "zh-Hans" => "正在读取 {done}/{total}", "en" => "Reading {done} of {total}"; done: app.scan_done, total: app.scan_total })
                        } else if app.scanning {
                            Progress(label: tr! { "zh-Hans" => "正在读取文件夹", "en" => "Reading the folders" })
                        } else if app.auto_matching {
                            Progress(label: tr! { "zh-Hans" => "正在匹配网易云 {done}/{total}", "en" => "Matching on NetEase {done}/{total}"; done: app.match_done, total: app.match_total })
                        }
                    }
                    // What is downloading, each with how far along it is.
                    if app.has_downloads {
                        Column(gap: 6, padding_x: 8, padding_y: 8) {
                            Text(content: tr! { "zh-Hans" => "正在下载", "en" => "Downloading" }, style: footnote, bold: true, emphasis: secondary)
                            ForEach(items: app.downloads, key: id) |download| {
                                Row(gap: 12, padding_y: 4, align: center) {
                                    Column(gap: 2, align: leading) {
                                        Text(content: download.name, lines: 1)
                                        Text(content: download.artists, style: caption, emphasis: secondary, lines: 1)
                                    }
                                    Spacer
                                    Column(width: if window.compact { 96 } else { 200 }) {
                                        Progress(value: download.progress, total: 1, label: tr! { "zh-Hans" => "下载进度", "en" => "Download Progress" })
                                    }
                                }
                            }
                        }
                    }
                    if app.has_local {
                        Column(padding_x: 8, padding_y: 8) {
                            Flow(gap: 10) {
                                if draft.local_filter == "" {
                                    Button(id: play_local, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36) => app.play(Source::Local, 0)
                                } else {
                                    Button(id: play_local_filtered, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36) => app.play_filtered(Source::Local, draft.local_filter, false)
                                }
                                if app.phone_folder == "" && !window.tv {
                                    Button(id: add_folder, label: tr! { "zh-Hans" => "添加文件夹", "en" => "Add Folder" }, icon: "plus", shape: capsule, height: 36, pick: draft.folder, files: "folder") => app.add_folder(draft.folder)
                                    if app.desktop || app.android {
                                        Button(id: auto_scan_local, label: tr! { "zh-Hans" => "扫描本机音乐", "en" => "Scan Device Music" }, icon: "magnifyingglass", shape: capsule, height: 36) => app.auto_scan_local()
                                    }
                                }
                                Picker(id: local_order, label: tr! { "zh-Hans" => "排序", "en" => "Sort By" }, label_hidden: true, selected: app.order, style: menu, shape: capsule, height: 36) => app.set_order(app.order)
                                reverse_order_button(app: app)
                                IconButton(id: rescan, icon: "arrow.clockwise", font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "重新扫描", "en" => "Scan Again" }) => app.rescan()
                                if !window.tv && !draft.local_filter_open {
                                    IconButton(id: open_local_filter, icon: "magnifyingglass", font_size: 15, height: 36, prominence: plain, label: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter Songs" }) => draft.local_filter_open.set(true)
                                }
                            }
                        }
                        if !window.tv && draft.local_filter_open {
                            Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                                Search(id: local_filter_input, value: draft.local_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 36, font_size: 14, auto_focus: true)
                                IconButton(id: close_local_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.local_filter_open.set(false)
                            }
                        }
                        if draft.local_filter == "" {
                            song_header(app: app)
                            Column(gap: 2) {
                                ForEach(items: app.local, key: id) |song| {
                                    song_row(app: app, song: song, source: Source::Local, full: true, removable: false)
                                }
                            }
                        } else {
                            Query(id: local_filter_query, query: app.filter_local(draft.local_filter)) |res| {
                                Column(gap: 0) {
                                    Row(padding_x: 12, padding_y: 4, align: center) {
                                        Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                        Spacer
                                    }
                                    if res.matched > 0 {
                                        song_header(app: app)
                                        Column(gap: 2) {
                                            ForEach(items: res.songs, key: id) |song| {
                                                song_row(app: app, song: song, source: Source::Local, full: true, removable: false)
                                            }
                                        }
                                    } else {
                                        Row {
                                            Spacer
                                            Column(gap: 10, padding_y: 40, align: center) {
                                                Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                                Button(id: clear_local_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.local_filter.set("")
                                            }
                                            Spacer
                                        }
                                    }
                                }
                            }
                        }
                        if !window.tv {
                            Shortcut(key: "cmd+f", enabled: active && !app.detail_overlay && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.local_filter_open.set(true)
                            Shortcut(key: "escape", enabled: active && !app.detail_overlay && draft.local_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.local_filter_open.set(false)
                        }
                    } else if !app.scanning {
                        Row {
                            Spacer
                            Column(gap: 20, padding_y: 64, align: center, appear: rise) {
                                sleeve_art()
                                Text(content: tr! { "zh-Hans" => "添加你的音乐", "en" => "Bring In Your Music" }, style: title2, bold: true)
                                if app.phone_folder != "" {
                                    Text(content: tr! { "zh-Hans" => "放进「文件」App 的「我的 iPhone › Enji」", "en" => "Put it in “On My iPhone › Enji” in the Files app" }, style: subheadline, emphasis: secondary)
                                    Button(id: rescan_phone, label: tr! { "zh-Hans" => "重新扫描", "en" => "Scan Again" }, icon: "arrow.clockwise", prominence: prominent, shape: capsule, height: 40) => app.rescan()
                                } else if (app.desktop || app.android) && !window.tv {
                                    Flow(gap: 10, align: center) {
                                        Button(id: auto_scan_first, label: tr! { "zh-Hans" => "扫描本机音乐", "en" => "Scan Device Music" }, icon: "magnifyingglass", prominence: prominent, shape: capsule, height: 40) => app.auto_scan_local()
                                        Button(id: add_first_folder, label: tr! { "zh-Hans" => "添加文件夹", "en" => "Add Folder" }, icon: "folder", shape: capsule, height: 40, pick: draft.folder, files: "folder") => app.add_folder(draft.folder)
                                    }
                                } else {
                                    Button(id: choose_first_folder, label: tr! { "zh-Hans" => "选择文件夹", "en" => "Choose a Folder" }, icon: "folder", prominence: prominent, shape: capsule, height: 40, pick: draft.folder, files: "folder") => app.add_folder(draft.folder)
                                }
                                Text(content: tr! { "zh-Hans" => "FLAC · ALAC · WAV · AIFF · MP3 · AAC · OGG", "en" => "FLAC · ALAC · WAV · AIFF · MP3 · AAC · OGG" }, style: caption, emphasis: tertiary)
                            }
                            Spacer
                        }
                    }
                    if !draft.local_filter_open {
                        Watch(value: true) => draft.local_filter.set("")
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_local_page(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "watch_local") {
            Column(gap: 6, variant: watch_page) {
                Watch(value: true) => app.ensure_local(true)
                Row(gap: 6, padding_x: 2, align: center) {
                    shelf_room()
                    Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, style: headline, bold: true, lines: 1)
                    Spacer
                }
                if app.scanning {
                    Progress(label: tr! { "zh-Hans" => "正在读取", "en" => "Reading" })
                }
                if app.has_local {
                    Button(id: play_local, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, width: fill) => app.play(Source::Local, 0)
                    Picker(id: local_order, label: tr! { "zh-Hans" => "排序", "en" => "Sort By" }, label_hidden: true, selected: app.order, style: menu) => app.set_order(app.order)
                    watch_reverse_order_button(app: app)
                    Column(gap: 2) {
                        ForEach(items: app.local, key: id) |song| {
                            song_row(app: app, song: song, source: Source::Local, full: true, removable: false)
                        }
                    }
                } else if !app.scanning {
                    Column(gap: 10, padding_y: 12, align: center) {
                        Text(content: tr! { "zh-Hans" => "暂无本地音乐", "en" => "No Local Music" }, style: callout, emphasis: secondary)
                        Button(id: rescan_phone, label: tr! { "zh-Hans" => "重新扫描", "en" => "Scan Again" }, icon: "arrow.clockwise", width: fill) => app.rescan()
                    }
                }
            }
        }
    }
}

/// What was played, the latest first, with when.
#[component]
pub fn history_page(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        if window.watch {
            watch_history_page(app: app)
        } else {
            ScrollView(restore_key: "history") {
                Column(gap: 0, padding_x: if window.compact { 8 } else { 24 }, padding_y: if window.compact { 4 } else { 20 }) {
                    Watch(value: true) => app.ensure_history()
                    shelf_room()
                    Row(gap: 12, padding_x: 8, padding_y: 12, align: center) {
                        Text(content: tr! { "zh-Hans" => "播放记录", "en" => "History" }, style: large_title)
                        Spacer
                        if app.has_history {
                            if !window.tv && !draft.history_filter_open {
                                IconButton(id: open_history_filter, icon: "magnifyingglass", font_size: 15, height: 32, prominence: plain, label: tr! { "zh-Hans" => "筛选记录", "en" => "Filter History" }) => draft.history_filter_open.set(true)
                            }
                            Button(id: clear_history, label: tr! { "zh-Hans" => "清空", "en" => "Clear" }, prominence: plain) => app.clear_history()
                        }
                    }
                    if app.has_history && !window.tv && draft.history_filter_open {
                        Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                            Search(id: history_filter_input, value: draft.history_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 36, font_size: 14, auto_focus: true)
                            IconButton(id: close_history_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.history_filter_open.set(false)
                        }
                    }
                    if app.has_history {
                        if draft.history_filter == "" {
                            Column(gap: 2) {
                                ForEach(items: app.history, key: key) |played| {
                                    history_row(app: app, played: played)
                                }
                            }
                        } else {
                            Query(id: history_filter_query, query: app.filter_history(draft.history_filter)) |res| {
                                Column(gap: 0) {
                                    Row(padding_x: 10, padding_y: 4, align: center) {
                                        Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                        Spacer
                                    }
                                    if res.matched > 0 {
                                        Column(gap: 2) {
                                            ForEach(items: res.items, key: key) |played| {
                                                history_row(app: app, played: played)
                                            }
                                        }
                                    } else {
                                        Row {
                                            Spacer
                                            Column(gap: 10, padding_y: 40, align: center) {
                                                Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                                Button(id: clear_history_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.history_filter.set("")
                                            }
                                            Spacer
                                        }
                                    }
                                }
                            }
                        }
                        if !window.tv {
                            Shortcut(key: "cmd+f", enabled: active && !app.detail_overlay && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.history_filter_open.set(true)
                            Shortcut(key: "escape", enabled: active && !app.detail_overlay && draft.history_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.history_filter_open.set(false)
                        }
                    } else {
                        Row {
                            Spacer
                            Column(gap: 20, padding_y: 64, align: center, appear: rise) {
                                turntable_art()
                                Text(content: tr! { "zh-Hans" => "还没有听过的歌", "en" => "Nothing Played Yet" }, style: title2, bold: true)
                                Row(gap: 10, align: center) {
                                    if app.has_local {
                                        Button(id: play_local_first, label: tr! { "zh-Hans" => "播放本地音乐", "en" => "Play Local Music" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 40) => app.play(Source::Local, 0)
                                    }
                                    // Where else to find something to play.
                                    Slot(id: history_empty)
                                }
                            }
                            Spacer
                        }
                    }
                    if !draft.history_filter_open {
                        Watch(value: true) => draft.history_filter.set("")
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_history_page(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "watch_history") {
            Column(gap: 6, variant: watch_page) {
                Watch(value: true) => app.ensure_history()
                Row(gap: 6, padding_x: 2, align: center) {
                    shelf_room()
                    Text(content: tr! { "zh-Hans" => "播放记录", "en" => "History" }, style: headline, bold: true, lines: 1)
                    Spacer
                }
                if app.has_history {
                    Column(gap: 2) {
                        ForEach(items: app.history, key: key) |played| {
                            history_row(app: app, played: played)
                        }
                    }
                    Button(id: clear_history, label: tr! { "zh-Hans" => "清空", "en" => "Clear" }, width: fill) => app.clear_history()
                } else {
                    Column(gap: 10, padding_y: 12, align: center) {
                        Text(content: tr! { "zh-Hans" => "还没有听过的歌", "en" => "Nothing Played Yet" }, style: callout, emphasis: secondary)
                        if app.has_local {
                            Button(id: play_local_first, label: tr! { "zh-Hans" => "播放本地音乐", "en" => "Play Local Music" }, icon: "play.fill", prominence: prominent, width: fill) => app.play(Source::Local, 0)
                        }
                    }
                }
            }
        }
    }
}

/// A song of the history: when it last played, and what can be done with
/// it.
#[component]
pub fn history_row(app: enji::Client, played: enji::Played) -> impl View {
    ui! {
        if app.has_track_actions {
            Button(id: played_with_plugins, label: played.song.name, variant: row) {
                history_line(app: app, played: played)
                ContextMenu {
                    MenuItem(id: played_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(Source::History, played.key)
                    MenuItem(id: played_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(Source::History, played.key)
                    MenuItem(id: played_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(Source::History, played.key)
                    MenuItem(id: played_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: played.song.artist_id > 0) => app.open_artist(played.song.artist_id)
                    MenuItem(id: played_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: played.song.album_id > 0) => app.open_album(played.song.album_id)
                    MenuItem(id: played_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: played.song.name != "") => app.copy_text(CopyKind::SongName, played.song.name)
                    MenuItem(id: played_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: played.song.artists != "") => app.copy_text(CopyKind::ArtistName, played.song.artists)
                    MenuItem(id: played_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(played.song, false)
                    Divider
                    MenuItem(id: played_remove, label: tr! { "zh-Hans" => "从播放记录中删除", "en" => "Remove from History" }, icon: "trash", role: destructive) => app.remove_history(played.key)
                }
            } => app.play(Source::History, played.key)
        } else {
            Button(id: played_song, label: played.song.name, variant: row) {
                history_line(app: app, played: played)
                ContextMenu {
                    MenuItem(id: history_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(Source::History, played.key)
                    MenuItem(id: history_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(Source::History, played.key)
                    MenuItem(id: history_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(Source::History, played.key)
                    MenuItem(id: history_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: played.song.artist_id > 0) => app.open_artist(played.song.artist_id)
                    MenuItem(id: history_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: played.song.album_id > 0) => app.open_album(played.song.album_id)
                    MenuItem(id: history_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: played.song.name != "") => app.copy_text(CopyKind::SongName, played.song.name)
                    MenuItem(id: history_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: played.song.artists != "") => app.copy_text(CopyKind::ArtistName, played.song.artists)
                    Divider
                    MenuItem(id: history_remove, label: tr! { "zh-Hans" => "从播放记录中删除", "en" => "Remove from History" }, icon: "trash", role: destructive) => app.remove_history(played.key)
                }
            } => app.play(Source::History, played.key)
        }
    }
}

#[component]
pub fn history_line(app: enji::Client, played: enji::Played) -> impl View {
    ui! {
        Row(gap: if window.watch { 8 } else { 14 }, padding_x: if window.watch { 6 } else { 12 }, padding_y: if window.watch { 5 } else { 7 }, align: center) {
            Stack(width: if window.watch { 34 } else { 44 }, height: if window.watch { 34 } else { 44 }) {
                cover_placeholder(side: if window.watch { 34.0 } else { 44.0 })
                Image(source: played.song.cover, width: if window.watch { 34 } else { 44 }, height: if window.watch { 34 } else { 44 }, fit: cover, corner: 6)
            }
            Column(gap: 3, align: leading) {
                if played.song.id == app.current_id {
                    Text(content: played.song.name, lines: 1, color: accent, bold: true, font_family: app.track_font)
                } else {
                    Text(content: played.song.name, lines: 1, font_family: app.track_font)
                }
                Row(gap: 4, align: center) {
                    if played.song.vip && !played.song.unavailable && !played.song.downloaded && played.song.file == "" && !window.watch {
                        vip_badge(member: app.member)
                    }
                    Text(content: played.song.artists, style: caption, emphasis: secondary, lines: 1, font_family: app.track_font)
                }
            }
            Spacer
            if !window.watch {
                Column(width: 96, align: trailing) {
                    Text(content: played.when, style: caption, emphasis: tertiary, lines: 1)
                }
            }
        }
    }
}

/// An album as a card: its cover, name, singer and year.
#[component]
pub fn album_card(app: enji::Client, album: enji::Album) -> impl View {
    ui! {
        Column(gap: 8, appear: rise) {
            Button(id: open_album, label: album.name, variant: card) {
                if app.cover_glow && !window.tv && !window.watch && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                    Image(source: album.cover, aspect: 1, fit: cover, corner: 12, glow: 1)
                } else {
                    Image(source: album.cover, aspect: 1, fit: cover, corner: 12)
                }
            } => app.open_album(album.id)
            Text(content: album.name, style: callout, lines: 2)
            Text(content: album.detail, style: caption, emphasis: secondary, lines: 1)
        }
    }
}

/// A singer as a round picture with their name.
#[component]
pub fn artist_card(app: enji::Client, artist: enji::Artist) -> impl View {
    ui! {
        Column(gap: 8, align: center, appear: rise) {
            Button(id: open_artist, label: artist.name, variant: card) {
                Image(source: artist.picture, aspect: 1, fit: cover, corner: 500)
            } => app.open_artist(artist.id)
            Text(content: artist.name, style: callout, lines: 1)
            Text(content: artist.detail, style: caption, emphasis: secondary, lines: 1)
        }
    }
}

/// A NetEase user as a round avatar with their nickname and signature.
#[component]
pub fn user_card(app: enji::Client, user: enji::User) -> impl View {
    ui! {
        Column(gap: 8, align: center, appear: rise) {
            Button(id: open_user, label: user.nickname, variant: card) {
                Image(source: user.avatar, aspect: 1, fit: cover, corner: 500)
            } => app.open_user(user.id)
            Text(content: user.nickname, style: callout, lines: 1)
            Text(content: user.signature, style: caption, emphasis: secondary, lines: 1)
        }
    }
}

/// What is open over the page: the playlist, album or singer opened last,
/// or the account, under the way back.
#[component]
pub fn detail_view(app: enji::Client) -> impl View {
    ui! {
        detail_layer(app: app, detail: app.detail, active: !app.detail_overlay)
    }
}

/// What is open over a full-screen overlay (such as phone search), kept
/// apart from whatever detail subpage sits under the overlay.
#[component]
pub fn overlay_detail_view(app: enji::Client) -> impl View {
    ui! {
        detail_layer(app: app, detail: app.overlay_detail, active: true)
    }
}

#[component]
pub fn detail_layer(
    app: enji::Client,
    detail: Detail,
    active: bool,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Stack(align: top_leading) {
            match detail {
                Detail::Album => {
                    if let Some(album) = app.album {
                        album_page(app: app, album: album, active: active)
                    }
                }
                Detail::Artist => {
                    if let Some(artist) = app.artist {
                        artist_page(app: app, artist: artist, active: active)
                    }
                }
                Detail::Playlist => {
                    if let Some(list) = app.opened {
                        playlist_page(app: app, list: list, active: active)
                    }
                }
                Detail::Account => {
                    account_page(app: app, active: active)
                }
                Detail::User => {
                    if let Some(user) = app.user {
                        user_page(app: app, user: user, active: active)
                    }
                }
                Detail::Page => {}
            }
            back_over(app: app)
            // On a phone, Android's Back goes back from each, as its button does.
            if window.compact || window.short || window.tv {
                Shortcut(
                    key: "escape",
                    enabled: active
                        && !(detail == Detail::Playlist && ((window.compact && draft.playlist_filter_open) || (!window.compact && draft.playlist_filter != "")))
                        && !(detail == Detail::Artist && draft.artist_filter_open)
                        && !(detail == Detail::User && draft.user_filter_open)
                ) => app.back()
            }
        }
    }
}

/// The way back, over the page so that it stays however far a long list
/// went. A TV has no pointer: its remote goes back, and the page has a
/// button to focus (see `back_row`).
#[component]
pub fn back_over(app: enji::Client) -> impl View {
    ui! {
        // As large as the buttons beside it: the search button on a phone,
        // the window's own elsewhere.
        if window.compact || window.short {
            if !window.tv && !window.watch {
                Column(padding_x: 16, padding_y: 12) {
                    IconButton(id: back, icon: "chevron.left", height: 44, font_size: 19, variant: round, label: tr! { "zh-Hans" => "返回", "en" => "Back" }) => app.back()
                }
            }
        } else if !window.tv && !window.watch {
            Column(padding_x: 24, padding_y: 12) {
                IconButton(id: back_small, icon: "chevron.left", height: 36, font_size: 15, variant: round, label: tr! { "zh-Hans" => "返回", "en" => "Back" }) => app.back()
            }
        }
    }
}

/// At the top of a page, the room for the way back over it; on a TV or watch,
/// the way back itself.
#[component]
pub fn back_row(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            Row(padding_x: 2) {
                IconButton(id: watch_back, icon: "chevron.left", height: 32, font_size: 15, label: tr! { "zh-Hans" => "返回", "en" => "Back" }) => app.back()
                Spacer
            }
        } else if window.tv {
            Column(height: 8) {
                Spacer
            }
        } else {
            Column(height: if window.compact { 8 } else { 52 }) {
                Spacer
            }
        }
    }
}

/// The account's own: its picture blurred behind who it is, with its
/// level, membership and the people around it.
#[component]
pub fn account_hero(app: enji::Client) -> impl View {
    ui! {
        Column(height: if window.compact { 330 } else { 290 }) {
            Stack(variant: hero, appearance: dark) {
                if !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                    Image(source: app.avatar, fit: cover, blur: 60)
                    Canvas(label: app.nickname) {
                        Shape(kind: rect, fill: surface.canvas, opacity: 0.6)
                    }
                } else {
                    Canvas(label: app.nickname) {
                        Shape(kind: rect, fill: surface.canvas)
                        Shape(kind: rect, fill_from: app.avatar)
                        Shape(kind: rect, fill: surface.canvas, opacity: 0.6)
                    }
                }
                Column(gap: 10, padding_x: 24, align: center) {
                    Spacer
                    Image(source: app.avatar, width: 92, height: 92, fit: cover, corner: 46)
                    Text(content: app.nickname, style: title2, bold: true, lines: 1)
                    if let Some(profile) = app.profile {
                        Row(gap: 8, align: center) {
                            Stack(variant: level) {
                                Column(padding_x: 8, padding_y: 2) {
                                    Text(content: tr! { "zh-Hans" => "Lv.{level}", "en" => "Lv.{level}"; level: profile.level }, style: caption, bold: true)
                                }
                            }
                            if profile.vip_until != "" {
                                Image(source: profile.vip_badge, width: 44, height: 18, fit: contain, label: tr! { "zh-Hans" => "黑胶 VIP", "en" => "VIP" })
                                Text(content: tr! { "zh-Hans" => "{date} 到期", "en" => "Until {date}"; date: profile.vip_until }, style: caption, emphasis: secondary, lines: 1)
                            }
                        }
                        if profile.signature != "" {
                            Text(content: profile.signature, style: subheadline, emphasis: secondary, lines: 2)
                        }
                        Row(gap: 20, align: center) {
                            Text(content: tr! { "zh-Hans" => "{n} 关注", "en" => "{n} Following"; n: profile.follows }, style: footnote)
                            Text(content: tr! { "zh-Hans" => "{n} 粉丝", "en" => "{n} Followers"; n: profile.fans }, style: footnote)
                            Text(content: tr! { "zh-Hans" => "{n} 动态", "en" => "{n} Posts"; n: profile.events }, style: footnote)
                        }
                    }
                    Spacer
                }
            }
        }
    }
}

/// One year of listening: how long, as a bar against the longest year.
#[component]
pub fn account_year(year: enji::ListenYear, opens: bool) -> impl View {
    ui! {
        Column(gap: 6, padding_x: 16, padding_y: 10) {
            Row(gap: 8, align: center) {
                Text(content: year.name, style: subheadline)
                Spacer
                Text(content: tr! { "zh-Hans" => "{n} 小时", "en" => "{n} h"; n: year.hours }, style: caption, emphasis: secondary, lines: 1)
                if opens {
                    Stack(variant: quiet) {
                        Label(title: tr! { "zh-Hans" => "打开", "en" => "Open" }, icon: "chevron.right", display: icon, font_size: 13)
                    }
                }
            }
            Progress(value: year.share, total: 1)
        }
    }
}

/// The years of listening; those with an annual report open it.
#[component]
pub fn account_years(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 8) {
            Column(padding_x: 16) {
                Text(content: tr! { "zh-Hans" => "每年听歌", "en" => "Year by Year" }, style: footnote, bold: true, emphasis: secondary)
            }
            Stack(variant: card) {
                Column(gap: 0) {
                    ForEach(items: app.listen_years, key: year) |year| {
                        if year.has_report && app.annual_report && !window.tv && !window.watch {
                            Button(id: open_report, label: tr! { "zh-Hans" => "{year} 年度听歌报告", "en" => "{year} Annual Report"; year: year.name }, variant: row) {
                                account_year(year: year, opens: true)
                            } => app.open_report(year.year)
                        } else {
                            account_year(year: year, opens: false)
                        }
                    }
                }
            }
        }
    }
}

/// What the account listened to most, all time or this week.
#[component]
pub fn account_top(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 8) {
            if window.watch {
                watch_account_top_header(app: app)
            } else {
                Row(gap: 12, padding_x: 16, align: center) {
                    Text(content: tr! { "zh-Hans" => "最常听", "en" => "Most Played" }, style: footnote, bold: true, emphasis: secondary)
                    Spacer
                    Picker(id: top_range, label: tr! { "zh-Hans" => "范围", "en" => "Range" }, label_hidden: true, selected: app.top_range, style: segmented) => app.set_top_range(app.top_range)
                }
            }
            Stack(variant: card) {
                Column(gap: 0) {
                    ForEach(items: app.top_songs, key: id) |song| {
                        if app.has_track_actions {
                            Button(id: top_song_with_plugins, label: song.name, variant: row) {
                                top_song_line(app: app, song: song)
                                ContextMenu {
                                    MenuItem(id: top_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                                    MenuItem(id: top_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                                    MenuItem(id: top_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                                }
                            } => app.play(Source::Top, song.index)
                        } else {
                            Button(id: top_song, label: song.name, variant: row) {
                                top_song_line(app: app, song: song)
                                ContextMenu {
                                    MenuItem(id: top_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                                    MenuItem(id: top_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                                }
                            } => app.play(Source::Top, song.index)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn top_song_line(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        Row(gap: if window.watch { 8 } else { 12 }, padding_x: if window.watch { 8 } else { 12 }, padding_y: if window.watch { 6 } else { 8 }, align: center) {
            if !window.watch {
                Column(width: 20, align: center) {
                    Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: song.rank }, style: caption, emphasis: secondary)
                }
            }
            Image(source: song.cover, width: if window.watch { 34 } else { 42 }, height: if window.watch { 34 } else { 42 }, fit: cover, corner: 6)
            Column(gap: 1, align: leading) {
                Text(content: song.name, style: subheadline, lines: 1, font_family: app.track_font)
                Row(gap: 4, align: center) {
                    if song.vip && !song.unavailable && !song.downloaded && song.file == "" && !window.watch {
                        vip_badge(member: app.member)
                    }
                    Text(content: song.artists, style: caption, emphasis: secondary, lines: 1, font_family: app.track_font)
                }
            }
            Spacer
            if !window.watch {
                Text(content: tr! { "zh-Hans" => "{n} 次", "en" => "{n}×"; n: song.plays }, style: caption, emphasis: secondary, lines: 1)
            }
        }
    }
}

#[component]
pub fn watch_account_top_header(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 6) {
            Text(content: tr! { "zh-Hans" => "最常听", "en" => "Most Played" }, style: footnote, bold: true, emphasis: secondary)
            Picker(id: top_range, label: tr! { "zh-Hans" => "范围", "en" => "Range" }, label_hidden: true, selected: app.top_range, style: menu) => app.set_top_range(app.top_range)
        }
    }
}

/// The signed-in account: who it is, what NetEase counted of it, its years
/// of listening with their annual reports, and what it played most.
#[component]
pub fn account_page(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        if window.watch {
            watch_account_page(app: app, active: active)
        } else {
            ScrollView(restore_key: if active { app.account_scroll_key } else { "" }) {
                Column(gap: 18, padding_x: if window.compact { 8 } else { 12 }) {
                    if window.tv {
                        back_row(app: app)
                    }
                    account_hero(app: app)
                    if !window.tv {
                        Column(gap: 8, align: center) {
                            Row(gap: 10, align: center) {
                                Button(id: pick_avatar, label: tr! { "zh-Hans" => "更换头像", "en" => "Change Avatar" }, icon: "photo", shape: capsule, enabled: !app.account_busy, pick: draft.avatar_file, files: ".webp .gif .png .jpg .jpeg") => app.upload_avatar(draft.avatar_file)
                                Button(id: edit_profile, label: tr! { "zh-Hans" => "编辑资料", "en" => "Edit Profile" }, icon: "square.and.pencil", shape: capsule, enabled: !app.account_busy) => app.begin_edit_profile()
                            }
                            if app.account_busy {
                                Row(gap: 8, align: center) {
                                    Progress
                                    if app.account_notice != "" {
                                        Text(content: app.account_notice, style: caption, emphasis: secondary, lines: 1)
                                    }
                                }
                            } else if app.account_notice != "" {
                                Text(content: app.account_notice, style: caption, emphasis: secondary, lines: 2)
                            }
                        }
                    }
                    if let Some(profile) = app.profile {
                        Column(gap: 10) {
                            Row(gap: 10) {
                                Stack(variant: card) {
                                    Row(padding_x: 14, padding_y: 12) {
                                        Column(gap: 2, align: leading) {
                                            Row(gap: 3, align: baseline) {
                                                Text(content: profile.hours, style: title2, bold: true, lines: 1)
                                                Text(content: tr! { "zh-Hans" => "小时", "en" => "h" }, style: caption, emphasis: secondary, lines: 1)
                                            }
                                            Text(content: tr! { "zh-Hans" => "听歌时长", "en" => "Time Listened" }, style: caption, emphasis: secondary, lines: 1)
                                        }
                                        Spacer
                                    }
                                }
                                Stack(variant: card) {
                                    Row(padding_x: 14, padding_y: 12) {
                                        Column(gap: 2, align: leading) {
                                            Row(gap: 3, align: baseline) {
                                                Text(content: profile.songs, style: title2, bold: true, lines: 1)
                                                Text(content: tr! { "zh-Hans" => "首", "en" => "" }, style: caption, emphasis: secondary, lines: 1)
                                            }
                                            Text(content: tr! { "zh-Hans" => "累计听歌", "en" => "Songs Listened" }, style: caption, emphasis: secondary, lines: 1)
                                        }
                                        Spacer
                                    }
                                }
                                Stack(variant: card) {
                                    Row(padding_x: 14, padding_y: 12) {
                                        Column(gap: 2, align: leading) {
                                            Row(gap: 3, align: baseline) {
                                                Text(content: profile.years, style: title2, bold: true, lines: 1)
                                                Text(content: tr! { "zh-Hans" => "年", "en" => "yr" }, style: caption, emphasis: secondary, lines: 1)
                                            }
                                            Text(content: tr! { "zh-Hans" => "注册", "en" => "Member For" }, style: caption, emphasis: secondary, lines: 1)
                                        }
                                        Spacer
                                    }
                                }
                            }
                            Row(gap: 10) {
                                Stack(variant: card) {
                                    Row(padding_x: 14, padding_y: 12) {
                                        Column(gap: 2, align: leading) {
                                            Row(gap: 3, align: baseline) {
                                                Text(content: profile.own_playlists, style: title2, bold: true, lines: 1)
                                            }
                                            Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Own Playlists" }, style: caption, emphasis: secondary, lines: 1)
                                        }
                                        Spacer
                                    }
                                }
                                Stack(variant: card) {
                                    Row(padding_x: 14, padding_y: 12) {
                                        Column(gap: 2, align: leading) {
                                            Row(gap: 3, align: baseline) {
                                                Text(content: profile.saved_playlists, style: title2, bold: true, lines: 1)
                                            }
                                            Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: caption, emphasis: secondary, lines: 1)
                                        }
                                        Spacer
                                    }
                                }
                                Stack(variant: card) {
                                    Row(padding_x: 14, padding_y: 12) {
                                        Column(gap: 2, align: leading) {
                                            Row(gap: 3, align: baseline) {
                                                Text(content: profile.artists, style: title2, bold: true, lines: 1)
                                            }
                                            Text(content: tr! { "zh-Hans" => "收藏的歌手", "en" => "Saved Artists" }, style: caption, emphasis: secondary, lines: 1)
                                        }
                                        Spacer
                                    }
                                }
                            }
                        }
                        if profile.level_goal != "0" {
                            Stack(variant: card) {
                                Column(gap: 8, padding_x: 16, padding_y: 14) {
                                    Row(gap: 8, align: center) {
                                        Text(content: tr! { "zh-Hans" => "Lv.{level}", "en" => "Lv.{level}"; level: profile.level }, style: subheadline, bold: true)
                                        Spacer
                                        Text(content: tr! { "zh-Hans" => "{now} / {goal} 首", "en" => "{now} / {goal} songs"; now: profile.level_songs, goal: profile.level_goal }, style: caption, emphasis: secondary)
                                    }
                                    Progress(value: profile.level_progress, total: 1)
                                }
                            }
                        }
                    }
                    Grid(min_width: 340, gap: 18) {
                        if app.has_listen_years {
                            account_years(app: app)
                        }
                        if app.has_top_songs {
                            account_top(app: app)
                        }
                    }
                    if app.has_medals {
                        Column(gap: 8) {
                            Row(gap: 8, padding_x: 16, align: center) {
                                Text(content: tr! { "zh-Hans" => "勋章", "en" => "Medals" }, style: footnote, bold: true, emphasis: secondary)
                                Spacer
                                Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: app.medal_count }, style: footnote, emphasis: secondary)
                            }
                            ScrollView(axis: horizontal, indicators: hidden) {
                                Row(gap: 10, padding_x: 8) {
                                    ForEach(items: app.medals, key: id) |medal| {
                                        Image(source: medal.picture, width: 64, height: 64, fit: contain, label: medal.name)
                                    }
                                }
                            }
                        }
                    }
                    Column(gap: 8) {
                        Column(padding_x: 16) {
                            Text(content: tr! { "zh-Hans" => "账号", "en" => "Accounts" }, style: footnote, bold: true, emphasis: secondary)
                        }
                        Stack(variant: card) {
                            Column(gap: 0) {
                                ForEach(items: app.accounts, key: uid) |acc| {
                                    if acc.active {
                                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                            Image(source: acc.avatar, width: 34, height: 34, fit: cover, corner: 17)
                                            Text(content: acc.nickname, style: subheadline, bold: true, lines: 1)
                                            Spacer
                                            Stack(variant: tint) {
                                                Label(title: tr! { "zh-Hans" => "当前账号", "en" => "Current Account" }, icon: "checkmark", display: icon, font_size: 14)
                                            }
                                        }
                                    } else {
                                        Row(gap: 6, padding_x: 8, padding_y: 4, align: center) {
                                            Button(id: switch_account, label: acc.nickname, variant: row, width: fill) {
                                                Row(gap: 12, padding_x: 8, padding_y: 6, align: center) {
                                                    Image(source: acc.avatar, width: 34, height: 34, fit: cover, corner: 17)
                                                    Text(content: acc.nickname, style: subheadline, lines: 1)
                                                    Spacer
                                                }
                                            } => app.switch_account(acc.uid)
                                            IconButton(id: remove_acc, icon: "trash", prominence: plain, label: tr! { "zh-Hans" => "移除账号", "en" => "Remove Account" }) => app.remove_account(acc.uid)
                                        }
                                    }
                                    Column(padding_x: 16) { Divider }
                                }
                                Button(id: add_account, label: tr! { "zh-Hans" => "添加账号", "en" => "Add Account" }, variant: row, width: fill) {
                                    Row(gap: 10, padding_x: 16, padding_y: 12, align: center) {
                                        Stack(variant: tint) {
                                            Label(title: tr! { "zh-Hans" => "添加账号", "en" => "Add Account" }, icon: "plus", display: icon, font_size: 15)
                                        }
                                        Text(content: tr! { "zh-Hans" => "添加账号", "en" => "Add Account" }, color: accent)
                                        Spacer
                                    }
                                } => app.add_account()
                            }
                        }
                    }
                    Column(padding_y: 8) {
                        Stack(variant: card) {
                            Button(id: settings_sign_out, label: tr! { "zh-Hans" => "退出登录", "en" => "Sign Out" }, variant: row) {
                                Row(padding_x: 16, padding_y: 13) {
                                    Spacer
                                    Text(content: tr! { "zh-Hans" => "退出登录", "en" => "Sign Out" }, color: accent)
                                    Spacer
                                }
                            } => app.sign_out()
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_account_page(app: enji::Client, active: bool) -> impl View {
    ui! {
        ScrollView(restore_key: if active { "watch_account" } else { "" }) {
            Column(gap: 10, variant: watch_page) {
                back_row(app: app)
                Column(gap: 6, align: center) {
                    Image(source: app.avatar, width: 56, height: 56, fit: cover, corner: 28)
                    Text(content: app.nickname, style: headline, bold: true, lines: 1)
                    if let Some(profile) = app.profile {
                        Text(content: tr! { "zh-Hans" => "Lv.{level} · {hours} 小时", "en" => "Lv.{level} · {hours} h"; level: profile.level, hours: profile.hours }, style: caption, emphasis: secondary)
                    }
                }
                if app.has_top_songs {
                    account_top(app: app)
                }
                Button(id: settings_sign_out, label: tr! { "zh-Hans" => "退出登录", "en" => "Sign Out" }, role: destructive, width: fill) => app.sign_out()
            }
        }
    }
}

/// An open album: its cover beside its name, singer and year, then its
/// songs.
#[component]
pub fn album_page(app: enji::Client, album: enji::Album, active: bool) -> impl View {
    ui! {
        ScrollView(restore_key: if active { app.album_scroll_key } else { "" }) {
            if window.watch {
                Column(gap: 0, variant: watch_page) {
                    back_row(app: app)
                    Column(gap: 8, padding_y: 6, align: center) {
                        Image(source: album.cover, width: 88, height: 88, fit: cover, corner: 12)
                        Text(content: album.name, style: headline, bold: true, lines: 2)
                        album_singer(app: app, album: album)
                        Text(content: app.album_meta, style: caption, emphasis: secondary)
                        album_actions(app: app, album: album)
                    }
                    Column(gap: 2, skeleton: app.album_loading) {
                        ForEach(items: app.album_songs, key: index) |song| {
                            song_row(app: app, song: song, source: Source::Album, full: true, removable: false)
                        }
                    }
                }
            } else {
                Column(gap: 0, padding_x: if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 8 } else { 24 }, padding_y: if window.compact { 4 } else { 12 }) {
                    back_row(app: app)
                    if window.compact {
                        Row(padding_x: 10, padding_y: 10) {
                            Spacer
                            Column(gap: 14, align: center) {
                                if app.cover_glow && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                                    Image(source: album.cover, width: 200, height: 200, fit: cover, corner: 14, glow: 1, glow_opacity: 0.35)
                                } else {
                                    Image(source: album.cover, width: 200, height: 200, fit: cover, corner: 14)
                                }
                                Column(gap: 6, align: center) {
                                    Text(content: album.name, style: title2, bold: true, lines: 2)
                                    album_singer(app: app, album: album)
                                    Text(content: app.album_meta, style: caption, emphasis: secondary)
                                }
                                album_actions(app: app, album: album)
                            }
                            Spacer
                        }
                    } else {
                        Row(gap: 32, padding_x: 8, padding_y: 16, align: center) {
                            if app.cover_glow && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                                Image(source: album.cover, width: 216, height: 216, fit: cover, corner: 16, glow: 1, glow_opacity: 0.35)
                            } else {
                                Image(source: album.cover, width: 216, height: 216, fit: cover, corner: 16)
                            }
                            Column(gap: 10, align: leading) {
                                Text(content: album.name, style: large_title, bold: true, lines: 2)
                                album_singer(app: app, album: album)
                                Text(content: app.album_meta, style: subheadline, emphasis: secondary)
                                if app.album_description != "" {
                                    Text(content: app.album_description, style: footnote, emphasis: secondary, lines: 2)
                                }
                                Column(padding_y: 6) {
                                    album_actions(app: app, album: album)
                                }
                            }
                            Spacer
                        }
                    }
                    song_header(app: app)
                    Column(gap: 2, skeleton: app.album_loading) {
                        ForEach(items: app.album_songs, key: index) |song| {
                            song_row(app: app, song: song, source: Source::Album, full: true, removable: false)
                        }
                    }
                }
            }
        }
    }
}

/// Who sang an album, a press opening them.
#[component]
pub fn album_singer(app: enji::Client, album: enji::Album) -> impl View {
    ui! {
        if app.album_artist != "" {
            Button(id: album_singer, label: app.album_artist, prominence: plain, enabled: album.artist_id > 0) => app.open_artist(album.artist_id)
        }
    }
}

#[component]
pub fn album_actions(app: enji::Client, album: enji::Album) -> impl View {
    ui! {
        if window.watch {
            watch_album_actions(app: app, album: album)
        } else if window.compact {
            Column(gap: 10, align: center) {
                Row(gap: 10, align: center) {
                    Button(id: play_album_compact, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.album_loading) => app.play(Source::Album, 0)
                    Button(id: shuffle_album_compact, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.album_loading) => app.shuffle(Source::Album)
                }
                if app.netease && album.id > 0 {
                    Row(gap: 10, align: center) {
                        if app.login == Login::In {
                            if app.album_subscribed {
                                Button(id: unsub_album_compact, label: tr! { "zh-Hans" => "已收藏", "en" => "Saved" }, icon: "star.fill", shape: capsule, height: 36, enabled: !app.album_loading && !app.album_sub_busy) => app.toggle_album_subscribe()
                            } else {
                                Button(id: sub_album_compact, label: tr! { "zh-Hans" => "收藏", "en" => "Save" }, icon: "star", shape: capsule, height: 36, enabled: !app.album_loading && !app.album_sub_busy) => app.toggle_album_subscribe()
                            }
                        }
                        if app.album_comments_total > 0 {
                            Button(id: album_comments_compact, label: tr! { "zh-Hans" => "评论 {count}", "en" => "Comments {count}"; count: app.album_comments_total }, icon: "text.bubble", shape: capsule, height: 36, enabled: !app.album_loading) => app.open_album_comments()
                        } else {
                            Button(id: album_comments_compact_empty, label: tr! { "zh-Hans" => "评论", "en" => "Comments" }, icon: "text.bubble", shape: capsule, height: 36, enabled: !app.album_loading) => app.open_album_comments()
                        }
                    }
                }
            }
        } else {
            Row(gap: 10, align: center) {
                if window.tv {
                    Button(id: tv_play_album, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.album_loading, default_focus: true) => app.play(Source::Album, 0)
                } else {
                    Button(id: play_album, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.album_loading) => app.play(Source::Album, 0)
                }
                Button(id: shuffle_album, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.album_loading) => app.shuffle(Source::Album)
                if app.netease && album.id > 0 {
                    if app.login == Login::In {
                        if app.album_subscribed {
                            Button(id: unsub_album, label: tr! { "zh-Hans" => "已收藏", "en" => "Saved" }, icon: "star.fill", shape: capsule, height: 36, enabled: !app.album_loading && !app.album_sub_busy) => app.toggle_album_subscribe()
                        } else {
                            Button(id: sub_album, label: tr! { "zh-Hans" => "收藏", "en" => "Save" }, icon: "star", shape: capsule, height: 36, enabled: !app.album_loading && !app.album_sub_busy) => app.toggle_album_subscribe()
                        }
                    }
                    if app.album_comments_total > 0 {
                        Button(id: open_album_comments, label: tr! { "zh-Hans" => "评论 {count}", "en" => "Comments {count}"; count: app.album_comments_total }, icon: "text.bubble", shape: capsule, height: 36, enabled: !app.album_loading) => app.open_album_comments()
                    } else {
                        Button(id: open_album_comments_empty, label: tr! { "zh-Hans" => "评论", "en" => "Comments" }, icon: "text.bubble", shape: capsule, height: 36, enabled: !app.album_loading) => app.open_album_comments()
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_album_actions(app: enji::Client, album: enji::Album) -> impl View {
    ui! {
        Column(gap: 6) {
            Button(id: play_album, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, width: fill, enabled: !app.album_loading) => app.play(Source::Album, 0)
            Button(id: shuffle_album, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", width: fill, enabled: !app.album_loading) => app.shuffle(Source::Album)
            if app.netease && album.id > 0 {
                if app.login == Login::In {
                    if app.album_subscribed {
                        Button(id: watch_unsub_album, label: tr! { "zh-Hans" => "已收藏", "en" => "Saved" }, icon: "star.fill", width: fill, enabled: !app.album_loading && !app.album_sub_busy) => app.toggle_album_subscribe()
                    } else {
                        Button(id: watch_sub_album, label: tr! { "zh-Hans" => "收藏", "en" => "Save" }, icon: "star", width: fill, enabled: !app.album_loading && !app.album_sub_busy) => app.toggle_album_subscribe()
                    }
                }
                Button(id: watch_album_comments, label: tr! { "zh-Hans" => "评论", "en" => "Comments" }, icon: "text.bubble", width: fill, enabled: !app.album_loading) => app.open_album_comments()
            }
        }
    }
}

/// An open singer: their picture beside their name and what they made,
/// their top songs, then their albums.
#[component]
pub fn artist_page(
    app: enji::Client,
    artist: enji::Artist,
    active: bool,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        ScrollView(restore_key: if active { app.artist_scroll_key } else { "" }) {
            if window.watch {
                Column(gap: 0, variant: watch_page) {
                    back_row(app: app)
                    Column(gap: 8, padding_y: 6, align: center) {
                        Image(source: artist.picture, width: 80, height: 80, fit: cover, corner: 40)
                        Text(content: artist.name, style: headline, bold: true, lines: 1)
                        Text(content: artist.detail, style: caption, emphasis: secondary)
                        artist_actions(app: app)
                    }
                    Column(padding_x: 4, padding_y: 8) {
                        Text(content: tr! { "zh-Hans" => "热门歌曲", "en" => "Top Songs" }, style: caption, bold: true)
                    }
                    Column(gap: 2, skeleton: app.artist_loading) {
                        ForEach(items: app.artist_songs, key: index) |song| {
                            song_row(app: app, song: song, source: Source::Artist, full: true, removable: false)
                        }
                    }
                    Column(padding_x: 4, padding_y: 10) {
                        Text(content: tr! { "zh-Hans" => "专辑", "en" => "Albums" }, style: caption, bold: true)
                    }
                    Column(gap: 4, skeleton: app.artist_loading, skeleton_count: 4) {
                        ForEach(items: app.artist_albums, key: id) |album| {
                            watch_album_row(app: app, album: album)
                        }
                    }
                }
            } else {
                Column(gap: 0, padding_x: if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 8 } else { 24 }, padding_y: if window.compact { 4 } else { 12 }) {
                    back_row(app: app)
                    if window.compact {
                        Row(padding_x: 10, padding_y: 10) {
                            Spacer
                            Column(gap: 12, align: center) {
                                Image(source: artist.picture, width: 160, height: 160, fit: cover, corner: 80)
                                Text(content: artist.name, style: title2, bold: true, lines: 1)
                                Text(content: artist.detail, style: caption, emphasis: secondary)
                                artist_actions(app: app)
                            }
                            Spacer
                        }
                    } else {
                        Row(gap: 32, padding_x: 8, padding_y: 16, align: center) {
                            Image(source: artist.picture, width: 200, height: 200, fit: cover, corner: 100)
                            Column(gap: 10, align: leading) {
                                Text(content: artist.name, style: large_title, bold: true, lines: 1)
                                Text(content: artist.detail, style: subheadline, emphasis: secondary)
                                if app.artist_description != "" {
                                    Text(content: app.artist_description, style: footnote, emphasis: secondary, lines: 3)
                                }
                                Column(padding_y: 6) {
                                    artist_actions(app: app)
                                }
                            }
                            Spacer
                        }
                    }
                    if !window.tv && draft.artist_filter_open {
                        Row(gap: 8, padding_x: 12, padding_y: 6, align: center) {
                            Search(id: artist_filter_input, value: draft.artist_filter, prompt: tr! { "zh-Hans" => "筛选歌曲或专辑", "en" => "Filter songs or albums" }, height: 36, font_size: 14, auto_focus: true)
                            IconButton(id: close_artist_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.artist_filter_open.set(false)
                        }
                    }
                    if draft.artist_filter == "" {
                        Column(padding_x: 12, padding_y: 8) {
                            Text(content: tr! { "zh-Hans" => "热门歌曲", "en" => "Top Songs" }, style: title3, bold: true)
                        }
                        song_header(app: app)
                        Column(gap: 2, skeleton: app.artist_loading) {
                            ForEach(items: app.artist_songs, key: index) |song| {
                                song_row(app: app, song: song, source: Source::Artist, full: true, removable: false)
                            }
                        }
                        Column(padding_x: 12, padding_y: 20) {
                            Text(content: tr! { "zh-Hans" => "专辑", "en" => "Albums" }, style: title3, bold: true)
                        }
                        Column(padding_x: 12, padding_y: 4) {
                            Grid(min_width: if window.tv { if window.short { 144 } else { 280 } } else { 150 }, gap: if window.tv { if window.short { 18 } else { 36 } } else { 22 }, cell_ratio: 1, cell_extra: if window.tv { if window.short { 58 } else { 96 } } else { 58 }, skeleton: app.artist_loading, skeleton_count: 6) {
                                ForEach(items: app.artist_albums, key: id, stagger: 0.02) |album| {
                                    album_card(app: app, album: album)
                                }
                            }
                        }
                    } else {
                        Query(id: artist_filter_query, query: app.filter_artist(draft.artist_filter)) |res| {
                            Column(gap: 0) {
                                if res.matched_songs == 0 && res.matched_albums == 0 {
                                    Row {
                                        Spacer
                                        Column(gap: 10, padding_y: 40, align: center) {
                                            Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                            Button(id: clear_artist_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.artist_filter.set("")
                                        }
                                        Spacer
                                    }
                                } else {
                                    if res.matched_songs > 0 {
                                        Row(gap: 8, padding_x: 12, padding_y: 8, align: center) {
                                            Text(content: tr! { "zh-Hans" => "热门歌曲", "en" => "Top Songs" }, style: title3, bold: true)
                                            Spacer
                                            Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched_songs, total: res.total_songs }, style: caption, emphasis: secondary)
                                        }
                                        song_header(app: app)
                                        Column(gap: 2) {
                                            ForEach(items: res.songs, key: index) |song| {
                                                song_row(app: app, song: song, source: Source::Artist, full: true, removable: false)
                                            }
                                        }
                                    }
                                    if res.matched_albums > 0 {
                                        Row(gap: 8, padding_x: 12, padding_y: 16, align: center) {
                                            Text(content: tr! { "zh-Hans" => "专辑", "en" => "Albums" }, style: title3, bold: true)
                                            Spacer
                                            Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched_albums, total: res.total_albums }, style: caption, emphasis: secondary)
                                        }
                                        Column(padding_x: 12, padding_y: 4) {
                                            Grid(min_width: 150, gap: 22, cell_ratio: 1, cell_extra: 58) {
                                                ForEach(items: res.albums, key: id) |album| {
                                                    album_card(app: app, album: album)
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !window.tv {
                        Shortcut(key: "cmd+f", enabled: active && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.artist_filter_open.set(true)
                        Shortcut(key: "escape", enabled: active && draft.artist_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.artist_filter_open.set(false)
                    }
                    Watch(value: app.artist_scroll_key) => draft.artist_filter_open.set(false)
                    Watch(value: app.artist_scroll_key) => draft.artist_filter.set("")
                    if !draft.artist_filter_open {
                        Watch(value: true) => draft.artist_filter.set("")
                    }
                }
            }
        }
    }
}

#[component]
pub fn artist_actions(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        if window.watch {
            watch_artist_actions(app: app)
        } else {
            Row(gap: 10, align: center) {
                if window.tv {
                    Button(id: tv_play_artist, label: tr! { "zh-Hans" => "播放热门歌曲", "en" => "Play Top Songs" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.artist_loading, default_focus: true) => app.play(Source::Artist, 0)
                    Button(id: tv_shuffle_artist, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.artist_loading) => app.shuffle(Source::Artist)
                } else {
                    if draft.artist_filter == "" {
                        Button(id: play_artist, label: tr! { "zh-Hans" => "播放热门歌曲", "en" => "Play Top Songs" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.artist_loading) => app.play(Source::Artist, 0)
                        Button(id: shuffle_artist, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.artist_loading) => app.shuffle(Source::Artist)
                    } else {
                        Button(id: play_artist_filtered, label: tr! { "zh-Hans" => "播放热门歌曲", "en" => "Play Top Songs" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.artist_loading) => app.play_filtered(Source::Artist, draft.artist_filter, false)
                        Button(id: shuffle_artist_filtered, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.artist_loading) => app.play_filtered(Source::Artist, draft.artist_filter, true)
                    }
                    if !draft.artist_filter_open {
                        IconButton(id: open_artist_filter, icon: "magnifyingglass", height: 36, font_size: 15, label: tr! { "zh-Hans" => "筛选歌曲或专辑", "en" => "Filter Songs or Albums" }) => draft.artist_filter_open.set(true)
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_artist_actions(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 6) {
            Button(id: play_artist, label: tr! { "zh-Hans" => "播放热门歌曲", "en" => "Play Top Songs" }, icon: "play.fill", prominence: prominent, width: fill, enabled: !app.artist_loading) => app.play(Source::Artist, 0)
            Button(id: shuffle_artist, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", width: fill, enabled: !app.artist_loading) => app.shuffle(Source::Artist)
        }
    }
}

/// An open NetEase user: their avatar, profile stats, playlists, and public
/// listening rank when available.
#[component]
pub fn user_page(
    app: enji::Client,
    user: enji::User,
    active: bool,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        ScrollView(restore_key: if active { app.user_scroll_key } else { "" }) {
            if window.watch {
                Column(gap: 8, variant: watch_page) {
                    back_row(app: app)
                    Column(gap: 6, padding_y: 4, align: center) {
                        Image(source: user.avatar, width: 72, height: 72, fit: cover, corner: 36)
                        Text(content: user.nickname, style: headline, bold: true, lines: 1)
                        if app.user_level > 0 {
                            Text(content: tr! { "zh-Hans" => "Lv.{level} · {fans} 粉丝", "en" => "Lv.{level} · {fans} Followers"; level: app.user_level, fans: app.user_followeds }, style: caption, emphasis: secondary)
                        }
                        if user.signature != "" {
                            Text(content: user.signature, style: caption, emphasis: secondary, lines: 2)
                        }
                    }
                    if app.user_error != "" {
                        Text(content: app.user_error, style: caption, emphasis: secondary)
                    }
                    if app.user_has_created_playlists || app.user_loading {
                        Column(padding_x: 4, padding_y: 4) {
                            Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Created Playlists" }, style: caption, bold: true)
                        }
                        Column(gap: 4, skeleton: app.user_loading && !app.user_has_created_playlists, skeleton_count: 3) {
                            ForEach(items: app.user_created_playlists, key: id) |list| {
                                watch_playlist_row(app: app, list: list)
                            }
                        }
                    }
                    if app.user_has_subscribed_playlists {
                        Column(padding_x: 4, padding_y: 4) {
                            Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: caption, bold: true)
                        }
                        Column(gap: 4) {
                            ForEach(items: app.user_subscribed_playlists, key: id) |list| {
                                watch_playlist_row(app: app, list: list)
                            }
                        }
                    }
                    if app.user_has_top_songs {
                        user_top_songs_section(app: app)
                    }
                }
            } else {
                Column(gap: 0, padding_x: if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 8 } else { 24 }, padding_y: if window.compact { 4 } else { 12 }) {
                    back_row(app: app)
                    if window.compact {
                        Row(padding_x: 10, padding_y: 10) {
                            Spacer
                            Column(gap: 10, align: center) {
                                Image(source: user.avatar, width: 120, height: 120, fit: cover, corner: 60)
                                Row(gap: 8, align: center) {
                                    Text(content: user.nickname, style: title2, bold: true, lines: 1)
                                    if app.user_level > 0 {
                                        Stack(variant: level) {
                                            Column(padding_x: 8, padding_y: 2) {
                                                Text(content: tr! { "zh-Hans" => "Lv.{level}", "en" => "Lv.{level}"; level: app.user_level }, style: caption, bold: true)
                                            }
                                        }
                                    }
                                }
                                if user.signature != "" {
                                    Text(content: user.signature, style: caption, emphasis: secondary, lines: 2)
                                }
                                if app.user_follows != "" || app.user_followeds != "" {
                                    Row(gap: 14, align: center) {
                                        Text(content: tr! { "zh-Hans" => "{n} 关注", "en" => "{n} Following"; n: app.user_follows }, style: footnote, emphasis: secondary)
                                        Text(content: tr! { "zh-Hans" => "{n} 粉丝", "en" => "{n} Followers"; n: app.user_followeds }, style: footnote, emphasis: secondary)
                                        if app.user_listen_songs != "" {
                                            Text(content: tr! { "zh-Hans" => "{n} 首听歌", "en" => "{n} Songs"; n: app.user_listen_songs }, style: footnote, emphasis: secondary)
                                        }
                                    }
                                }
                            }
                            Spacer
                        }
                        if !window.tv && !draft.user_filter_open && (app.user_has_created_playlists || app.user_has_subscribed_playlists || app.user_has_top_songs) {
                            Row(padding_x: 12, padding_y: 4, align: center) {
                                Spacer
                                IconButton(id: phone_open_user_filter, icon: "magnifyingglass", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "筛选歌单或歌曲", "en" => "Filter Playlists or Songs" }) => draft.user_filter_open.set(true)
                            }
                        }
                    } else {
                        Row(gap: 28, padding_x: 8, padding_y: 16, align: center) {
                            Image(source: user.avatar, width: 160, height: 160, fit: cover, corner: 80)
                            Column(gap: 10, align: leading) {
                                Row(gap: 10, align: center) {
                                    Text(content: user.nickname, style: large_title, bold: true, lines: 1)
                                    if app.user_level > 0 {
                                        Stack(variant: level) {
                                            Column(padding_x: 8, padding_y: 2) {
                                                Text(content: tr! { "zh-Hans" => "Lv.{level}", "en" => "Lv.{level}"; level: app.user_level }, style: caption, bold: true)
                                            }
                                        }
                                    }
                                }
                                if app.user_follows != "" || app.user_followeds != "" {
                                    Row(gap: 16, align: center) {
                                        Text(content: tr! { "zh-Hans" => "{n} 关注", "en" => "{n} Following"; n: app.user_follows }, style: subheadline, emphasis: secondary)
                                        Text(content: tr! { "zh-Hans" => "{n} 粉丝", "en" => "{n} Followers"; n: app.user_followeds }, style: subheadline, emphasis: secondary)
                                        if app.user_listen_songs != "" {
                                            Text(content: tr! { "zh-Hans" => "累计听歌 {n} 首", "en" => "{n} Songs Listened"; n: app.user_listen_songs }, style: subheadline, emphasis: secondary)
                                        }
                                        if app.user_years != "" {
                                            Text(content: tr! { "zh-Hans" => "{n} 年", "en" => "{n} yr"; n: app.user_years }, style: subheadline, emphasis: secondary)
                                        }
                                    }
                                }
                                if user.signature != "" {
                                    Text(content: user.signature, style: footnote, emphasis: secondary, lines: 3)
                                }
                            }
                            Spacer
                            if !window.tv && !draft.user_filter_open && (app.user_has_created_playlists || app.user_has_subscribed_playlists || app.user_has_top_songs) {
                                IconButton(id: open_user_filter, icon: "magnifyingglass", height: 36, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "筛选歌单或歌曲", "en" => "Filter Playlists or Songs" }) => draft.user_filter_open.set(true)
                            }
                        }
                    }
                    if !window.tv && draft.user_filter_open {
                        Row(gap: 8, padding_x: 12, padding_y: 6, align: center) {
                            Search(id: user_filter_input, value: draft.user_filter, prompt: tr! { "zh-Hans" => "筛选歌单或歌曲", "en" => "Filter playlists or songs" }, height: 36, font_size: 14, auto_focus: true)
                            IconButton(id: close_user_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.user_filter_open.set(false)
                        }
                    }
                    if app.user_error != "" {
                        Column(padding_x: 12, padding_y: 12) {
                            Text(content: app.user_error, style: subheadline, emphasis: secondary)
                        }
                    }
                    if draft.user_filter == "" {
                        if app.user_has_created_playlists || app.user_loading {
                            Column(padding_x: 12, padding_y: 12) {
                                Text(content: tr! { "zh-Hans" => "创建的歌单", "en" => "Created Playlists" }, style: title3, bold: true)
                            }
                            Column(padding_x: 12, padding_y: 4) {
                                Grid(min_width: if window.tv { if window.short { 144 } else { 280 } } else { 150 }, gap: if window.tv { if window.short { 18 } else { 36 } } else { 22 }, cell_ratio: 1, cell_extra: if window.tv { if window.short { 58 } else { 96 } } else { 58 }, skeleton: app.user_loading && !app.user_has_created_playlists, skeleton_count: 6) {
                                    ForEach(items: app.user_created_playlists, key: id, stagger: 0.02) |list| {
                                        playlist_card(app: app, list: list)
                                    }
                                }
                            }
                        }
                        if app.user_has_subscribed_playlists {
                            Column(padding_x: 12, padding_y: 16) {
                                Text(content: tr! { "zh-Hans" => "收藏的歌单", "en" => "Saved Playlists" }, style: title3, bold: true)
                            }
                            Column(padding_x: 12, padding_y: 4) {
                                Grid(min_width: if window.tv { if window.short { 144 } else { 280 } } else { 150 }, gap: if window.tv { if window.short { 18 } else { 36 } } else { 22 }, cell_ratio: 1, cell_extra: if window.tv { if window.short { 58 } else { 96 } } else { 58 }) {
                                    ForEach(items: app.user_subscribed_playlists, key: id, stagger: 0.02) |list| {
                                        playlist_card(app: app, list: list)
                                    }
                                }
                            }
                        }
                        if app.user_has_top_songs {
                            Column(padding_x: 12, padding_y: 16) {
                                user_top_songs_section(app: app)
                            }
                        }
                    } else {
                        Query(id: user_filter_query, query: app.filter_user(draft.user_filter)) |res| {
                            Column(gap: 0) {
                                Row(padding_x: 12, padding_y: 4, align: center) {
                                    Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                    Spacer
                                }
                                if res.matched > 0 {
                                    Column(gap: 16, padding_x: 12, padding_y: 4) {
                                        Grid(min_width: 150, gap: 22, cell_ratio: 1, cell_extra: 58) {
                                            ForEach(items: res.created_playlists, key: id) |list| {
                                                playlist_card(app: app, list: list)
                                            }
                                            ForEach(items: res.subscribed_playlists, key: id) |list| {
                                                playlist_card(app: app, list: list)
                                            }
                                        }
                                        Column(gap: 0) {
                                            ForEach(items: res.top_songs, key: index) |song| {
                                                user_top_song_row(app: app, song: song)
                                            }
                                        }
                                    }
                                } else {
                                    Row {
                                        Spacer
                                        Column(gap: 10, padding_y: 40, align: center) {
                                            Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                            Button(id: clear_user_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.user_filter.set("")
                                        }
                                        Spacer
                                    }
                                }
                            }
                        }
                    }
                    if !window.tv {
                        Shortcut(key: "cmd+f", enabled: active && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.user_filter_open.set(true)
                        Shortcut(key: "escape", enabled: active && draft.user_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.user_filter_open.set(false)
                    }
                    Watch(value: app.user_scroll_key) => draft.user_filter_open.set(false)
                    Watch(value: app.user_scroll_key) => draft.user_filter.set("")
                    if !draft.user_filter_open {
                        Watch(value: true) => draft.user_filter.set("")
                    }
                }
            }
        }
    }
}

/// A user's public listening rank, shown only when NetEase returns songs.
#[component]
pub fn user_top_songs_section(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 10) {
            if window.watch {
                Column(padding_x: 4) {
                    Text(content: tr! { "zh-Hans" => "听歌排行", "en" => "Most Played" }, style: caption, bold: true)
                }
            } else {
                Text(content: tr! { "zh-Hans" => "听歌排行", "en" => "Most Played" }, style: title3, bold: true)
            }
            Stack(variant: card) {
                Column(gap: 0) {
                    ForEach(items: app.user_top_songs, key: index) |song| {
                        user_top_song_row(app: app, song: song)
                    }
                }
            }
        }
    }
}

#[component]
pub fn user_top_song_row(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        if app.has_track_actions {
            Button(id: user_top_song_with_plugins, label: song.name, variant: row) {
                top_song_line(app: app, song: song)
                ContextMenu {
                    MenuItem(id: user_top_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: user_top_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: user_top_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                }
            } => app.play(Source::UserTop, song.index)
        } else {
            Button(id: user_top_song, label: song.name, variant: row) {
                top_song_line(app: app, song: song)
                ContextMenu {
                    MenuItem(id: user_top_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: user_top_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                }
            } => app.play(Source::UserTop, song.index)
        }
    }
}

/// An open playlist: its cover beside its name, who made it and what it
/// holds, then its songs.
#[component]
pub fn playlist_page(
    app: enji::Client,
    list: enji::Playlist,
    active: bool,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        ScrollView(
            restore_key: if active { app.opened_scroll_key } else { "" },
            scroll_to: app.opened_locate_index,
            scroll_key: app.opened_locate_tick,
            anchor: 0.35,
            arrival: nudge,
        ) {
            if window.watch {
                Column(gap: 0, variant: watch_page) {
                    back_row(app: app)
                    Column(gap: 8, padding_y: 6, align: center) {
                        if list.cover.url != "" {
                            Image(source: list.cover, width: 88, height: 88, fit: cover, corner: 12)
                        } else {
                            Image(source: "assets/cover-place.png", width: 88, height: 88, fit: cover, corner: 12)
                        }
                        Text(content: list.name, style: headline, bold: true, lines: 2)
                        playlist_owner(app: app)
                        Text(content: app.opened_meta, style: caption, emphasis: secondary)
                        phone_playlist_actions(app: app, list: list)
                    }
                    Column(gap: 2, skeleton: app.opened_loading) {
                        ForEach(items: app.opened_songs, key: index) |song| {
                            song_row(app: app, song: song, source: Source::Playlist, full: true, removable: app.opened_owned)
                        }
                    }
                    if app.opened_more {
                        Row(padding_y: 8) {
                            Spacer
                            Progress(label: tr! { "zh-Hans" => "已加载 {done} / {total}", "en" => "Loaded {done} of {total}"; done: app.opened_loaded, total: app.opened_total })
                            Spacer
                        }
                    }
                }
            } else {
                Column(gap: 0, padding_x: if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 8 } else { 24 }, padding_y: if window.compact { 4 } else { 12 }) {
                    back_row(app: app)
                    if window.compact {
                        Row(padding_x: 10, padding_y: 10) {
                            Spacer
                            Column(gap: 14, align: center) {
                                if list.cover.url != "" {
                                    if app.cover_glow && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                                        Image(source: list.cover, width: 200, height: 200, fit: cover, corner: 14, glow: 1, glow_opacity: 0.35)
                                    } else {
                                        Image(source: list.cover, width: 200, height: 200, fit: cover, corner: 14)
                                    }
                                } else {
                                    Image(source: "assets/cover-place.png", width: 200, height: 200, fit: cover, corner: 14)
                                }
                                Column(gap: 6, align: center) {
                                    Text(content: list.name, style: title2, bold: true, lines: 2)
                                    playlist_owner(app: app)
                                    Text(content: app.opened_meta, style: caption, emphasis: secondary)
                                }
                            }
                            Spacer
                        }
                        Column(padding_x: 12, padding_y: 6) {
                            phone_playlist_actions(app: app, list: list)
                        }
                    } else {
                        Row(gap: 32, padding_x: 8, padding_y: 16, align: center) {
                            if list.cover.url != "" {
                                if app.cover_glow && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                                    Image(source: list.cover, width: 216, height: 216, fit: cover, corner: 16, glow: 1, glow_opacity: 0.35)
                                } else {
                                    Image(source: list.cover, width: 216, height: 216, fit: cover, corner: 16)
                                }
                            } else {
                                Image(source: "assets/cover-place.png", width: 216, height: 216, fit: cover, corner: 16)
                            }
                            Column(gap: 10, align: leading) {
                                Text(content: list.name, style: large_title, bold: true, lines: 2)
                                playlist_owner(app: app)
                                Text(content: app.opened_meta, style: subheadline, emphasis: secondary)
                                if app.opened_description != "" {
                                    Text(content: app.opened_description, style: footnote, emphasis: secondary, lines: 2)
                                }
                                Column(padding_y: 6) {
                                    playlist_actions(app: app, list: list)
                                }
                            }
                        }
                    }
                    if !window.tv && !window.watch && !window.compact {
                        Row(gap: 8, padding_x: 12, padding_y: 6, align: center) {
                            Spacer
                            Column(width: 300) {
                                if draft.playlist_filter_focus == 1 {
                                    Search(id: playlist_filter_input_focus_a, value: draft.playlist_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 34, font_size: 13, auto_focus: true)
                                } else if draft.playlist_filter_focus == 2 {
                                    Search(id: playlist_filter_input_focus_b, value: draft.playlist_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 34, font_size: 13, auto_focus: true)
                                } else {
                                    Search(id: playlist_filter_input, value: draft.playlist_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 34, font_size: 13)
                                }
                            }
                        }
                    } else if window.compact && !window.tv && !window.watch && draft.playlist_filter_open {
                        Row(gap: 8, padding_x: 12, padding_y: 6, align: center) {
                            Search(id: phone_playlist_filter_input, value: draft.playlist_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 36, font_size: 14, auto_focus: true)
                            IconButton(id: close_playlist_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.playlist_filter_open.set(false)
                        }
                    }
                    if draft.playlist_filter == "" {
                        song_header(app: app)
                        // In the scroll view, rows are built as they come into view:
                        // a playlist of a thousand songs does not fetch a thousand
                        // covers at once.
                        Column(gap: 2, skeleton: app.opened_loading) {
                            ForEach(items: app.opened_songs, key: index) |song| {
                                song_row(app: app, song: song, source: Source::Playlist, full: true, removable: app.opened_owned)
                            }
                        }
                        if app.opened_more {
                            Row(padding_y: 12) {
                                Spacer
                                Progress(label: tr! { "zh-Hans" => "已加载 {done} / {total}", "en" => "Loaded {done} of {total}"; done: app.opened_loaded, total: app.opened_total })
                                Spacer
                            }
                        }
                    } else {
                        Query(id: playlist_filter_query, query: app.filter_playlist(draft.playlist_filter)) |res| {
                            Column(gap: 0) {
                                Row(gap: 8, padding_x: 12, padding_y: 4, align: center) {
                                    Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                    Spacer
                                    if app.opened_more {
                                        Progress(label: tr! { "zh-Hans" => "已加载 {done} / {total}", "en" => "Loaded {done} of {total}"; done: app.opened_loaded, total: app.opened_total })
                                    }
                                }
                                if res.matched > 0 {
                                    song_header(app: app)
                                    Column(gap: 2) {
                                        ForEach(items: res.songs, key: index) |song| {
                                            song_row(app: app, song: song, source: Source::Playlist, full: true, removable: app.opened_owned)
                                        }
                                    }
                                } else {
                                    Row {
                                        Spacer
                                        Column(gap: 10, padding_y: 40, align: center) {
                                            Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                            Button(id: clear_playlist_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.playlist_filter.set("")
                                        }
                                        Spacer
                                    }
                                }
                            }
                        }
                    }
                    if !window.tv && !window.watch {
                        if window.compact {
                            Shortcut(key: "cmd+f", enabled: active && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.playlist_filter_open.set(true)
                            Shortcut(key: "escape", enabled: active && draft.playlist_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.playlist_filter_open.set(false)
                        } else {
                            Shortcut(key: "cmd+f", enabled: active && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.playlist_filter_focus.set(if draft.playlist_filter_focus == 1 { 2 } else { 1 })
                            Shortcut(key: "escape", enabled: active && draft.playlist_filter != "" && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.playlist_filter.set("")
                        }
                    }
                    Watch(value: app.opened_scroll_key) => draft.playlist_filter_open.set(false)
                    Watch(value: app.opened_scroll_key) => draft.playlist_filter_focus.set(0)
                    Watch(value: app.opened_scroll_key) => draft.playlist_filter.set("")
                    if !window.compact && draft.playlist_filter_open {
                        Watch(value: true) => draft.playlist_filter_open.set(false)
                    }
                    if window.compact && draft.playlist_filter_focus != 0 {
                        Watch(value: true) => draft.playlist_filter_focus.set(0)
                    }
                    if window.compact && !draft.playlist_filter_open {
                        Watch(value: true) => draft.playlist_filter.set("")
                    }
                }
            }
        }
    }
}

/// Who made the open playlist, with their picture; a press opens their page.
#[component]
pub fn playlist_owner(app: enji::Client) -> impl View {
    ui! {
        if app.opened_owner != "" {
            if app.opened_owner_id > 0 {
                Button(id: open_playlist_owner, label: app.opened_owner, variant: bare, cursor: pointer) {
                    Row(gap: 8, align: center) {
                        Image(source: app.opened_owner_avatar, width: 22, height: 22, fit: cover, corner: 11)
                        Text(content: app.opened_owner, style: subheadline, lines: 1)
                    }
                } => app.open_user(app.opened_owner_id)
            } else {
                Row(gap: 8, align: center) {
                    Image(source: app.opened_owner_avatar, width: 22, height: 22, fit: cover, corner: 11)
                    Text(content: app.opened_owner, style: subheadline, lines: 1)
                }
            }
        }
    }
}

#[component]
pub fn playlist_actions(
    app: enji::Client,
    list: enji::Playlist,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Flow(gap: 8) {
            if window.tv {
                Button(id: tv_play_all, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.opened_loading, default_focus: true) => app.play(Source::Playlist, 0)
                Button(id: tv_shuffle_all, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.opened_loading) => app.shuffle(Source::Playlist)
            } else if draft.playlist_filter == "" {
                Button(id: play_all, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.opened_loading) => app.play(Source::Playlist, 0)
                Button(id: shuffle_all, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.opened_loading) => app.shuffle(Source::Playlist)
            } else {
                Button(id: play_all_filtered, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 36, enabled: !app.opened_loading) => app.play_filtered(Source::Playlist, draft.playlist_filter, false)
                Button(id: shuffle_all_filtered, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 36, enabled: !app.opened_loading) => app.play_filtered(Source::Playlist, draft.playlist_filter, true)
            }
            Picker(id: playlist_order, label: tr! { "zh-Hans" => "排序", "en" => "Sort By" }, label_hidden: true, selected: app.order, style: menu, shape: capsule, height: 36) => app.set_order(app.order)
            reverse_order_button(app: app)
            if app.opened_has_current {
                locate_current_button(app: app)
            }
            if app.opened_owned && !window.tv && !window.watch {
                Button(id: edit_playlist, label: tr! { "zh-Hans" => "编辑", "en" => "Edit" }, icon: "square.and.pencil", shape: capsule, height: 36, enabled: !app.opened_loading) => app.begin_edit_playlist()
            }
            if (app.login == Login::In || list.id < 0) && app.opened_is_default {
                Menu(id: playlist_more_default, label: tr! { "zh-Hans" => "更多", "en" => "More" }, icon: "ellipsis", style: icon, shape: capsule, height: 36) {
                    MenuItem(id: undo_default, label: tr! { "zh-Hans" => "不再直接打开这个歌单", "en" => "Stop Opening This Playlist First" }, icon: "house") => app.set_default_playlist(0)
                }
            } else if app.login == Login::In || list.id < 0 {
                Menu(id: playlist_more, label: tr! { "zh-Hans" => "更多", "en" => "More" }, icon: "ellipsis", style: icon, shape: capsule, height: 36) {
                    MenuItem(id: make_default, label: tr! { "zh-Hans" => "在「我的歌单」直接打开", "en" => "Open First in My Playlists" }, icon: "house") => app.set_default_playlist(list.id)
                }
            }
        }
    }
}

/// The open playlist's actions on a phone, too narrow for them in one row:
/// play and shuffle share the width, the order and the rest go under them.
#[component]
pub fn phone_playlist_actions(
    app: enji::Client,
    list: enji::Playlist,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        if window.watch {
            watch_playlist_actions(app: app)
        } else {
            Column(gap: 12) {
                Row(gap: 12, align: center) {
                    if window.tv {
                        Button(id: tv_play_all, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 44, width: fill, enabled: !app.opened_loading, default_focus: true) => app.play(Source::Playlist, 0)
                        Button(id: tv_shuffle_all, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 44, width: fill, enabled: !app.opened_loading) => app.shuffle(Source::Playlist)
                    } else if draft.playlist_filter == "" {
                        Button(id: play_all, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 44, width: fill, enabled: !app.opened_loading) => app.play(Source::Playlist, 0)
                        Button(id: shuffle_all, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 44, width: fill, enabled: !app.opened_loading) => app.shuffle(Source::Playlist)
                    } else {
                        Button(id: play_all_filtered, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, shape: capsule, height: 44, width: fill, enabled: !app.opened_loading) => app.play_filtered(Source::Playlist, draft.playlist_filter, false)
                        Button(id: shuffle_all_filtered, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", shape: capsule, height: 44, width: fill, enabled: !app.opened_loading) => app.play_filtered(Source::Playlist, draft.playlist_filter, true)
                    }
                }
                Flow(gap: 8) {
                    Picker(id: playlist_order, label: tr! { "zh-Hans" => "排序", "en" => "Sort By" }, label_hidden: true, selected: app.order, style: menu, shape: capsule, height: 36) => app.set_order(app.order)
                    reverse_order_button(app: app)
                    if app.opened_has_current {
                        locate_current_button(app: app)
                    }
                    if !window.tv && !window.watch && !draft.playlist_filter_open {
                        Button(id: phone_open_playlist_filter, label: tr! { "zh-Hans" => "搜索", "en" => "Search" }, icon: "magnifyingglass", shape: capsule, height: 36) => draft.playlist_filter_open.set(true)
                    }
                    if app.opened_owned && !window.tv && !window.watch {
                        Button(id: phone_edit_playlist, label: tr! { "zh-Hans" => "编辑", "en" => "Edit" }, icon: "square.and.pencil", shape: capsule, height: 36, enabled: !app.opened_loading) => app.begin_edit_playlist()
                    }
                    if (app.login == Login::In || list.id < 0) && app.opened_is_default {
                        Menu(id: playlist_more_default, label: tr! { "zh-Hans" => "更多", "en" => "More" }, icon: "ellipsis", style: icon, height: 36) {
                            MenuItem(id: undo_default, label: tr! { "zh-Hans" => "不再直接打开这个歌单", "en" => "Stop Opening This Playlist First" }, icon: "house") => app.set_default_playlist(0)
                        }
                    } else if app.login == Login::In || list.id < 0 {
                        Menu(id: playlist_more, label: tr! { "zh-Hans" => "更多", "en" => "More" }, icon: "ellipsis", style: icon, height: 36) {
                            MenuItem(id: make_default, label: tr! { "zh-Hans" => "在「我的歌单」直接打开", "en" => "Open First in My Playlists" }, icon: "house") => app.set_default_playlist(list.id)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_playlist_actions(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 6) {
            Button(id: play_all, label: tr! { "zh-Hans" => "播放全部", "en" => "Play All" }, icon: "play.fill", prominence: prominent, width: fill, enabled: !app.opened_loading) => app.play(Source::Playlist, 0)
            Button(id: shuffle_all, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }, icon: "shuffle", width: fill, enabled: !app.opened_loading) => app.shuffle(Source::Playlist)
            Picker(id: playlist_order, label: tr! { "zh-Hans" => "排序", "en" => "Sort By" }, label_hidden: true, selected: app.order, style: menu) => app.set_order(app.order)
            watch_reverse_order_button(app: app)
            if app.opened_has_current {
                watch_locate_current_button(app: app)
            }
        }
    }
}

#[component]
pub fn locate_current_button(app: enji::Client) -> impl View {
    ui! {
        if app.opened_locating {
            IconButton(id: locate_current_waiting, icon: "scope", height: 36, font_size: 15, prominence: prominent, enabled: false, label: tr! { "zh-Hans" => "正在定位当前播放", "en" => "Locating Playing Song" }) => app.locate_current_in_playlist()
        } else {
            IconButton(id: locate_current, icon: "scope", height: 36, font_size: 15, label: tr! { "zh-Hans" => "定位当前播放", "en" => "Locate Playing Song" }) => app.locate_current_in_playlist()
        }
    }
}

#[component]
pub fn watch_locate_current_button(app: enji::Client) -> impl View {
    ui! {
        Button(id: watch_locate_current, label: tr! { "zh-Hans" => "定位当前播放", "en" => "Locate Playing" }, icon: "scope", width: fill, enabled: !app.opened_locating) => app.locate_current_in_playlist()
    }
}

#[component]
pub fn reverse_order_button(app: enji::Client) -> impl View {
    ui! {
        if app.order_reversed {
            IconButton(id: normal_order, icon: "arrow.up.arrow.down", height: 36, font_size: 15, prominence: prominent, label: tr! { "zh-Hans" => "取消倒序", "en" => "Normal Order" }) => app.set_order_reversed(false)
        } else {
            IconButton(id: reverse_order, icon: "arrow.up.arrow.down", height: 36, font_size: 15, label: tr! { "zh-Hans" => "倒序", "en" => "Reverse Order" }) => app.set_order_reversed(true)
        }
    }
}

#[component]
pub fn watch_reverse_order_button(app: enji::Client) -> impl View {
    ui! {
        if app.order_reversed {
            Button(id: normal_order, label: tr! { "zh-Hans" => "倒序", "en" => "Reverse Order" }, icon: "checkmark", prominence: prominent, width: fill) => app.set_order_reversed(false)
        } else {
            Button(id: reverse_order, label: tr! { "zh-Hans" => "倒序", "en" => "Reverse Order" }, icon: "arrow.up.arrow.down", width: fill) => app.set_order_reversed(true)
        }
    }
}

#[component]
pub fn watch_playlist_row(app: enji::Client, list: enji::Playlist) -> impl View {
    ui! {
        if list.owned && !list.liked {
            Button(id: open_own_list, label: list.name, variant: row, width: fill) {
                Row(gap: 10, variant: watch_row, align: center) {
                    if list.cover.url != "" {
                        Image(source: list.cover, width: 34, height: 34, fit: cover, corner: 6)
                    } else {
                        Image(source: "assets/cover-place.png", width: 34, height: 34, fit: cover, corner: 6)
                    }
                    Column(gap: 1, align: leading) {
                        Text(content: list.name, style: callout, lines: 1)
                        Text(content: list.detail, style: caption, emphasis: secondary, lines: 1)
                    }
                    Spacer
                }
                ContextMenu {
                    MenuItem(id: play_own_list, label: tr! { "zh-Hans" => "播放", "en" => "Play" }, icon: "play.fill") => app.play_playlist(list.id)
                    Divider
                    MenuItem(id: delete_list, label: tr! { "zh-Hans" => "删除歌单", "en" => "Delete Playlist" }, icon: "trash", role: destructive) => app.ask_delete_playlist(list.id)
                }
            } => app.show_playlist(list)
        } else {
            Button(id: open_list, label: list.name, variant: row, width: fill) {
                Row(gap: 10, variant: watch_row, align: center) {
                    if list.cover.url != "" {
                        Image(source: list.cover, width: 34, height: 34, fit: cover, corner: 6)
                    } else {
                        Image(source: "assets/cover-place.png", width: 34, height: 34, fit: cover, corner: 6)
                    }
                    Column(gap: 1, align: leading) {
                        Text(content: list.name, style: callout, lines: 1)
                        Text(content: list.detail, style: caption, emphasis: secondary, lines: 1)
                    }
                    Spacer
                }
                ContextMenu {
                    MenuItem(id: play_list, label: tr! { "zh-Hans" => "播放", "en" => "Play" }, icon: "play.fill") => app.play_playlist(list.id)
                }
            } => app.show_playlist(list)
        }
    }
}

#[component]
pub fn watch_album_row(app: enji::Client, album: enji::Album) -> impl View {
    ui! {
        Button(id: open_album, label: album.name, variant: row, width: fill) {
            Row(gap: 10, variant: watch_row, align: center) {
                Image(source: album.cover, width: 34, height: 34, fit: cover, corner: 6)
                Column(gap: 1, align: leading) {
                    Text(content: album.name, style: callout, lines: 1)
                    Text(content: album.detail, style: caption, emphasis: secondary, lines: 1)
                }
                Spacer
            }
        } => app.open_album(album.id)
    }
}

#[component]
pub fn watch_artist_row(app: enji::Client, artist: enji::Artist) -> impl View {
    ui! {
        Button(id: open_artist, label: artist.name, variant: row, width: fill) {
            Row(gap: 10, variant: watch_row, align: center) {
                Image(source: artist.picture, width: 34, height: 34, fit: cover, corner: 17)
                Column(gap: 1, align: leading) {
                    Text(content: artist.name, style: callout, lines: 1)
                    Text(content: artist.detail, style: caption, emphasis: secondary, lines: 1)
                }
                Spacer
            }
        } => app.open_artist(artist.id)
    }
}

#[component]
pub fn watch_user_row(app: enji::Client, user: enji::User) -> impl View {
    ui! {
        Button(id: open_user, label: user.nickname, variant: row, width: fill) {
            Row(gap: 10, variant: watch_row, align: center) {
                Image(source: user.avatar, width: 34, height: 34, fit: cover, corner: 17)
                Column(gap: 1, align: leading) {
                    Text(content: user.nickname, style: callout, lines: 1)
                    if user.signature != "" {
                        Text(content: user.signature, style: caption, emphasis: secondary, lines: 1)
                    }
                }
                Spacer
            }
        } => app.open_user(user.id)
    }
}

#[component]
pub fn playlist_card(app: enji::Client, list: enji::Playlist) -> impl View {
    ui! {
        Column(gap: 8, appear: rise) {
            if list.owned && !list.liked {
                Button(id: open_own_list, label: list.name, variant: card) {
                    if list.cover.url != "" {
                        if app.cover_glow && !window.tv && !window.watch && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                            Image(source: list.cover, aspect: 1, fit: cover, corner: 12, glow: 1)
                        } else {
                            Image(source: list.cover, aspect: 1, fit: cover, corner: 12)
                        }
                    } else {
                        Image(source: "assets/cover-place.png", aspect: 1, fit: cover, corner: 12)
                    }
                    ContextMenu {
                        MenuItem(id: play_own_list, label: tr! { "zh-Hans" => "播放", "en" => "Play" }, icon: "play.fill") => app.play_playlist(list.id)
                        Divider
                        MenuItem(id: delete_list, label: tr! { "zh-Hans" => "删除歌单", "en" => "Delete Playlist" }, icon: "trash", role: destructive) => app.ask_delete_playlist(list.id)
                    }
                } => app.show_playlist(list)
            } else {
                Button(id: open_list, label: list.name, variant: card) {
                    if list.cover.url != "" {
                        if app.cover_glow && !window.tv && !window.watch && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                            Image(source: list.cover, aspect: 1, fit: cover, corner: 12, glow: 1)
                        } else {
                            Image(source: list.cover, aspect: 1, fit: cover, corner: 12)
                        }
                    } else {
                        Image(source: "assets/cover-place.png", aspect: 1, fit: cover, corner: 12)
                    }
                    ContextMenu {
                        MenuItem(id: play_list, label: tr! { "zh-Hans" => "播放", "en" => "Play" }, icon: "play.fill") => app.play_playlist(list.id)
                    }
                } => app.show_playlist(list)
            }
            Text(content: list.name, style: callout, lines: 2)
            Text(content: list.detail, style: caption, emphasis: secondary, lines: 1)
        }
    }
}

/// A song in a list, and what can be done with it: played next, queued,
/// added to a playlist; out of the account's own open playlist with
/// `removable`.
#[component]
pub fn song_row(
    app: enji::Client,
    song: enji::Song,
    source: Source,
    full: bool,
    removable: bool,
) -> impl View {
    ui! {
        if window.tv {
            tv_song_row(app: app, song: song, source: source, full: full, removable: removable)
        } else if app.has_track_actions {
            song_row_with_plugin_actions(app: app, song: song, source: source, full: full, removable: removable)
        } else if removable && song.downloaded && song.file != "" {
            Button(id: own_dl_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: own_dl_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: own_dl_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: own_dl_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: own_dl_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: own_dl_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: own_dl_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: own_dl_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    Divider
                    MenuItem(id: own_dl_song_delete, label: tr! { "zh-Hans" => "删除本地文件", "en" => "Delete Local File" }, icon: "trash", role: destructive) => app.ask_delete_download(song.file, song.name)
                    MenuItem(id: own_dl_song_remove, label: tr! { "zh-Hans" => "从歌单中删除", "en" => "Remove from Playlist" }, icon: "trash", role: destructive) => app.remove_from_playlist(song.index)
                }
            } => app.play(source, song.index)
        } else if removable {
            Button(id: own_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: own_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: own_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: own_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: own_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: own_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: own_song_download, label: tr! { "zh-Hans" => "下载", "en" => "Download" }, icon: "arrow.down.circle", enabled: song.id > 0 && !song.unavailable) => app.download(source, song.index)
                    MenuItem(id: own_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: own_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    Divider
                    MenuItem(id: song_remove, label: tr! { "zh-Hans" => "从歌单中删除", "en" => "Remove from Playlist" }, icon: "trash", role: destructive) => app.remove_from_playlist(song.index)
                }
            } => app.play(source, song.index)
        } else if song.downloaded && song.file != "" && app.netease {
            Button(id: dl_song, label: song.name, variant: row) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: dl_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: dl_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: dl_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: dl_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: dl_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: dl_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: dl_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    Divider
                    MenuItem(id: dl_song_match, label: tr! { "zh-Hans" => "匹配网易云歌曲…", "en" => "Match on NetEase…" }, icon: "link") => app.begin_matching(source, song.index)
                    MenuItem(id: dl_song_delete, label: tr! { "zh-Hans" => "删除本地文件", "en" => "Delete Local File" }, icon: "trash", role: destructive) => app.ask_delete_download(song.file, song.name)
                }
            } => app.play(source, song.index)
        } else if song.file != "" && app.netease {
            Button(id: file_song, label: song.name, variant: row) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: file_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: file_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: file_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: file_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: file_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: file_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: file_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    Divider
                    MenuItem(id: file_song_match, label: tr! { "zh-Hans" => "匹配网易云歌曲…", "en" => "Match on NetEase…" }, icon: "link") => app.begin_matching(source, song.index)
                }
            } => app.play(source, song.index)
        } else if !app.netease && song.downloaded && song.file != "" {
            Button(id: plain_dl_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: plain_dl_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: plain_dl_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: plain_dl_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: plain_dl_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: plain_dl_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    Divider
                    MenuItem(id: plain_dl_song_delete, label: tr! { "zh-Hans" => "删除本地文件", "en" => "Delete Local File" }, icon: "trash", role: destructive) => app.ask_delete_download(song.file, song.name)
                }
            } => app.play(source, song.index)
        } else if !app.netease {
            Button(id: plain_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: plain_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: plain_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: plain_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: plain_song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: plain_song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                }
            } => app.play(source, song.index)
        } else {
            Button(id: song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: song_download, label: tr! { "zh-Hans" => "下载", "en" => "Download" }, icon: "arrow.down.circle", enabled: song.id > 0 && !song.unavailable) => app.download(source, song.index)
                    MenuItem(id: song_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: song_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                }
            } => app.play(source, song.index)
        }
    }
}

/// TV song row with an explicit trailing action menu so remote users never
/// have to discover hidden long-press context menus.
#[component]
pub fn tv_song_row(
    app: enji::Client,
    song: enji::Song,
    source: Source,
    full: bool,
    removable: bool,
) -> impl View {
    ui! {
        Row(gap: if window.short { 6 } else { 12 }, align: center) {
            Button(id: tv_song_play, label: song.name, variant: row, width: fill, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
            } => app.play(source, song.index)
            Menu(id: tv_song_more, label: tr! { "zh-Hans" => "更多操作", "en" => "More Actions" }, icon: "ellipsis", style: icon, height: if window.short { 40 } else { 56 }) {
                MenuItem(id: tv_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill", enabled: !song.unavailable) => app.play_next(source, song.index)
                MenuItem(id: tv_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet", enabled: !song.unavailable) => app.add_to_queue(source, song.index)
                MenuItem(id: tv_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                if app.netease && song.artist_id > 0 {
                    MenuItem(id: tv_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle") => app.open_artist(song.artist_id)
                }
                if app.netease && song.album_id > 0 {
                    MenuItem(id: tv_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2") => app.open_album(song.album_id)
                }
                if app.has_track_actions {
                    MenuItem(id: tv_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                }
                if removable {
                    Divider
                    MenuItem(id: tv_song_remove, label: tr! { "zh-Hans" => "从歌单中删除", "en" => "Remove from Playlist" }, icon: "trash", role: destructive) => app.remove_from_playlist(song.index)
                }
            }
        }
    }
}

/// ContextMenu takes a fixed list of native MenuItems. Choose the menu with
/// the extra entry only when it can open; never leave a dead item in the
/// ordinary menu. The plugin entry, unlike playback, takes the record itself.
#[component]
pub fn song_row_with_plugin_actions(
    app: enji::Client,
    song: enji::Song,
    source: Source,
    full: bool,
    removable: bool,
) -> impl View {
    ui! {
        if removable && song.downloaded && song.file != "" {
            Button(id: own_dl_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: own_dl_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: own_dl_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: own_dl_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: own_dl_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: own_dl_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: own_dl_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: own_dl_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: own_dl_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                    Divider
                    MenuItem(id: own_dl_song_delete, label: tr! { "zh-Hans" => "删除本地文件", "en" => "Delete Local File" }, icon: "trash", role: destructive) => app.ask_delete_download(song.file, song.name)
                    MenuItem(id: own_dl_song_remove, label: tr! { "zh-Hans" => "从歌单中删除", "en" => "Remove from Playlist" }, icon: "trash", role: destructive) => app.remove_from_playlist(song.index)
                }
            } => app.play(source, song.index)
        } else if removable {
            Button(id: own_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: own_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: own_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: own_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: own_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: own_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: own_song_download, label: tr! { "zh-Hans" => "下载", "en" => "Download" }, icon: "arrow.down.circle", enabled: song.id > 0 && !song.unavailable) => app.download(source, song.index)
                    MenuItem(id: own_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: own_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: own_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                    Divider
                    MenuItem(id: song_remove, label: tr! { "zh-Hans" => "从歌单中删除", "en" => "Remove from Playlist" }, icon: "trash", role: destructive) => app.remove_from_playlist(song.index)
                }
            } => app.play(source, song.index)
        } else if song.downloaded && song.file != "" && app.netease {
            Button(id: dl_song, label: song.name, variant: row) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: dl_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: dl_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: dl_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: dl_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: dl_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: dl_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: dl_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: dl_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                    Divider
                    MenuItem(id: dl_song_match, label: tr! { "zh-Hans" => "匹配网易云歌曲…", "en" => "Match on NetEase…" }, icon: "link") => app.begin_matching(source, song.index)
                    MenuItem(id: dl_song_delete, label: tr! { "zh-Hans" => "删除本地文件", "en" => "Delete Local File" }, icon: "trash", role: destructive) => app.ask_delete_download(song.file, song.name)
                }
            } => app.play(source, song.index)
        } else if song.file != "" && app.netease {
            Button(id: file_song, label: song.name, variant: row) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: file_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: file_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: file_song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: file_song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: file_song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: file_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: file_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: file_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                    Divider
                    MenuItem(id: file_song_match, label: tr! { "zh-Hans" => "匹配网易云歌曲…", "en" => "Match on NetEase…" }, icon: "link") => app.begin_matching(source, song.index)
                }
            } => app.play(source, song.index)
        } else if !app.netease && song.downloaded && song.file != "" {
            Button(id: plain_dl_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: plain_dl_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: plain_dl_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: plain_dl_song_add_p, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: plain_dl_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: plain_dl_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: plain_dl_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                    Divider
                    MenuItem(id: plain_dl_song_delete, label: tr! { "zh-Hans" => "删除本地文件", "en" => "Delete Local File" }, icon: "trash", role: destructive) => app.ask_delete_download(song.file, song.name)
                }
            } => app.play(source, song.index)
        } else if !app.netease {
            Button(id: plain_song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: plain_song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: plain_song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: plain_song_add_p, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: plain_song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: plain_song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: plain_song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                }
            } => app.play(source, song.index)
        } else {
            Button(id: song, label: song.name, variant: row, enabled: !song.unavailable) {
                song_line(app: app, song: song, full: full, marked: !(source == Source::Local || source == Source::LocalResults))
                ContextMenu {
                    MenuItem(id: song_next, label: tr! { "zh-Hans" => "下一首播放", "en" => "Play Next" }, icon: "forward.fill") => app.play_next(source, song.index)
                    MenuItem(id: song_queue, label: tr! { "zh-Hans" => "加入播放队列", "en" => "Add to Queue" }, icon: "list.bullet") => app.add_to_queue(source, song.index)
                    MenuItem(id: song_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(source, song.index)
                    MenuItem(id: song_artist, label: tr! { "zh-Hans" => "查看歌手", "en" => "Go to Artist" }, icon: "person.crop.circle", enabled: song.artist_id > 0) => app.open_artist(song.artist_id)
                    MenuItem(id: song_album, label: tr! { "zh-Hans" => "查看专辑", "en" => "Go to Album" }, icon: "square.grid.2x2", enabled: song.album_id > 0) => app.open_album(song.album_id)
                    MenuItem(id: song_download, label: tr! { "zh-Hans" => "下载", "en" => "Download" }, icon: "arrow.down.circle", enabled: song.id > 0 && !song.unavailable) => app.download(source, song.index)
                    MenuItem(id: song_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: song_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: song_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                }
            } => app.play(source, song.index)
        }
    }
}

/// Marks a NetEase song that needs VIP to play in full: accented when the
/// signed-in account is not a member, muted when it is.
#[component]
pub fn vip_badge(member: bool) -> impl View {
    ui! {
        if member {
            Stack(variant: vip_muted) {
                Column(padding_x: 4, padding_y: 1) {
                    Text(content: tr! { "zh-Hans" => "VIP", "en" => "VIP" }, font_size: 9, bold: true, emphasis: secondary, lines: 1)
                }
            }
        } else {
            Stack(variant: vip) {
                Column(padding_x: 4, padding_y: 1) {
                    Text(content: tr! { "zh-Hans" => "VIP", "en" => "VIP" }, font_size: 9, bold: true, color: accent, lines: 1)
                }
            }
        }
    }
}

/// What a song's row shows: its number, or a speaker while it plays; its
/// cover, name and singers, marked when Enji downloaded it or, with
/// `marked`, when a copy is here; with `full` on a wide window its album;
/// its length.
#[component]
pub fn song_line(app: enji::Client, song: enji::Song, full: bool, marked: bool) -> impl View {
    ui! {
        Row(gap: if window.watch { 8 } else { 14 }, padding_x: if window.watch { 6 } else { 12 }, padding_y: if window.watch { 5 } else { 7 }, align: center) {
            if full && !window.compact && !window.watch {
                Column(width: 28, align: center) {
                    if song.id == app.current_id {
                        Stack(variant: tint) {
                            Label(title: tr! { "zh-Hans" => "正在播放", "en" => "Playing" }, icon: "speaker.wave.2", display: icon, font_size: 13)
                        }
                    } else {
                        Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: song.rank }, style: callout, emphasis: tertiary)
                    }
                }
            }
            Stack(width: if window.watch { 34 } else { 44 }, height: if window.watch { 34 } else { 44 }) {
                cover_placeholder(side: if window.watch { 34.0 } else { 44.0 })
                if song.cover.url != "" {
                    Image(source: song.cover, width: if window.watch { 34 } else { 44 }, height: if window.watch { 34 } else { 44 }, fit: cover, corner: 6)
                }
            }
            Column(gap: if window.watch { 1 } else { 3 }, align: leading) {
                if song.id == app.current_id {
                    Text(content: song.name, lines: 1, color: accent, bold: true, font_family: app.track_font)
                } else {
                    Text(content: song.name, lines: 1, font_family: app.track_font)
                }
                Row(gap: 4, align: center) {
                    if song.downloaded {
                        Stack(variant: quiet) {
                            Label(title: tr! { "zh-Hans" => "已下载", "en" => "Downloaded" }, icon: "arrow.down.circle", display: icon, font_size: 11)
                        }
                    } else if marked && song.file != "" {
                        Stack(variant: quiet) {
                            Label(title: tr! { "zh-Hans" => "本地", "en" => "On This Device" }, icon: "folder", display: icon, font_size: 11)
                        }
                    } else if song.vip && !song.unavailable && song.file == "" && !window.watch {
                        vip_badge(member: app.member)
                    }
                    Text(content: song.artists, style: caption, emphasis: secondary, lines: 1, font_family: app.track_font)
                }
            }
            Spacer
            if full && !window.compact && !window.watch {
                Column(width: 240, align: leading) {
                    Text(content: song.album, style: subheadline, emphasis: secondary, lines: 1)
                }
            }
            // How many times it was played, where the list counts them.
            if full && app.show_plays && !window.watch {
                Column(width: if window.compact { 36 } else if window.tv { 104 } else { 52 }, align: trailing) {
                    if song.plays > 0 {
                        Text(content: tr! { "zh-Hans" => "{n}", "en" => "{n}"; n: song.plays }, style: caption, emphasis: secondary)
                    } else {
                        Text(content: tr! { "zh-Hans" => "–", "en" => "–" }, style: caption, emphasis: tertiary)
                    }
                }
            }
            if !window.watch {
                Column(width: if window.tv { 104 } else { 44 }, align: trailing) {
                    Text(content: song.duration, style: caption, emphasis: tertiary, lines: 1)
                }
            }
        }
    }
}

/// Over a list of songs on a wide window: what each column of the rows is.
#[component]
pub fn song_header(app: enji::Client) -> impl View {
    ui! {
        if !window.compact && !window.watch {
            Column(gap: 6, padding_y: 6) {
                Row(gap: 14, padding_x: 12, align: center) {
                    Column(width: 28, align: center) {
                        Text(content: tr! { "zh-Hans" => "#", "en" => "#" }, style: caption, emphasis: tertiary)
                    }
                    Text(content: tr! { "zh-Hans" => "标题", "en" => "Title" }, style: caption, emphasis: tertiary)
                    Spacer
                    Column(width: 240, align: leading) {
                        Text(content: tr! { "zh-Hans" => "专辑", "en" => "Album" }, style: caption, emphasis: tertiary)
                    }
                    if app.show_plays {
                        Column(width: if window.tv { 104 } else { 52 }, align: trailing) {
                            Text(content: tr! { "zh-Hans" => "播放", "en" => "Plays" }, style: caption, emphasis: tertiary)
                        }
                    }
                    Column(width: if window.tv { 104 } else { 44 }, align: trailing) {
                        Text(content: tr! { "zh-Hans" => "时长", "en" => "Time" }, style: caption, emphasis: tertiary)
                    }
                }
                Divider
            }
        }
    }
}

// MARK: - Playing

/// The bar under the pages, there with or without a song: the controls at
/// the leading end, the song with its progress filling the room beside
/// them, the volume at the trailing end.
// The song's place, each in a view of its own: it moves several times a
// second, and only what reads it draws again.

#[component]
pub fn bar_time(app: enji::Client) -> impl View {
    ui! {
        Text(content: tr! { "zh-Hans" => "{elapsed} / {total}", "en" => "{elapsed} / {total}"; elapsed: app.elapsed, total: app.total }, style: caption, emphasis: secondary, lines: 1)
    }
}

#[component]
pub fn bar_slider(app: enji::Client) -> impl View {
    ui! {
        Slider(id: bar_progress, label: tr! { "zh-Hans" => "播放进度", "en" => "Progress" }, label_hidden: true, current: app.progress, min: 0, max: 1) => app.seek(app.progress)
    }
}

#[component]
pub fn phone_progress(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 2) {
            Slider(id: phone_progress, label: tr! { "zh-Hans" => "播放进度", "en" => "Progress" }, label_hidden: true, current: app.progress, min: 0, max: 1) => app.seek(app.progress)
            Row {
                Text(content: app.elapsed, style: caption, emphasis: secondary, lines: 1)
                Spacer
                Text(content: app.total, style: caption, emphasis: secondary, lines: 1)
            }
        }
    }
}

#[component]
pub fn now_progress(app: enji::Client) -> impl View {
    ui! {
        Row(gap: 10, align: center) {
            Text(content: app.elapsed, style: caption, emphasis: secondary, lines: 1)
            Slider(id: now_progress, label: tr! { "zh-Hans" => "播放进度", "en" => "Progress" }, label_hidden: true, current: app.progress, min: 0, max: 1) => app.seek(app.progress)
            Text(content: app.total, style: caption, emphasis: secondary, lines: 1)
        }
    }
}

#[component]
pub fn tv_progress(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 4) {
            Slider(id: tv_progress, label: tr! { "zh-Hans" => "播放进度", "en" => "Progress" }, label_hidden: true, current: app.progress, min: 0, max: 1) => app.seek(app.progress)
            Row {
                Text(content: app.elapsed, style: caption, emphasis: secondary, lines: 1)
                Spacer
                Text(content: app.total, style: caption, emphasis: secondary, lines: 1)
            }
        }
    }
}

#[component]
pub fn player_bar(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Row(gap: 24, padding_x: 20, padding_y: 10, align: center) {
            Row(gap: 16, align: center) {
                mode_button(app: app)
                together_button(app: app)
                IconButton(id: bar_previous, icon: "backward.fill", font_size: 17, prominence: plain, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
                if app.playing {
                    IconButton(id: bar_pause, icon: "pause.fill", font_size: 26, prominence: plain, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                } else {
                    IconButton(id: bar_play, icon: "play.fill", font_size: 26, prominence: plain, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                }
                IconButton(id: bar_next, icon: "forward.fill", font_size: 17, prominence: plain, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
                PopoverButton(id: bar_queue, presented: draft.bar_queue_open, label: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, icon: "list.bullet", font_size: 16, prominence: plain) {
                    queue_list(app: app, width: 380.0, active: draft.bar_queue_open)
                }
            }
            Row(gap: 12, align: center) {
                if let Some(song) = app.current {
                    Button(id: open_now, label: tr! { "zh-Hans" => "正在播放：{name}", "en" => "Now playing: {name}"; name: song.name }, variant: card) {
                        Stack(width: 44, height: 44) {
                            cover_placeholder(side: 44.0)
                            Image(source: song.cover, width: 44, height: 44, fit: cover, corner: 8)
                        }
                    } => draft.now.set(true)
                } else {
                    cover_placeholder(side: 44.0)
                }
                Column(gap: 4) {
                    Row(gap: 8, align: center) {
                        if let Some(song) = app.current {
                            Row(gap: 8, align: center) {
                                Text(content: song.name, style: callout, bold: true, lines: 1, font_family: app.track_font)
                                if app.netease && song.artist_id > 0 && song.artists != "" {
                                    Button(id: bar_artists, label: song.artists, variant: bare, cursor: pointer) {
                                        Text(content: song.artists, style: callout, emphasis: secondary, lines: 1, font_family: app.track_font)
                                    } => app.open_current_artists()
                                } else {
                                    Text(content: song.artists, style: callout, emphasis: secondary, lines: 1, font_family: app.track_font)
                                }
                                if app.preview {
                                    Text(content: tr! { "zh-Hans" => "试听", "en" => "Preview" }, style: caption2, color: accent)
                                }
                            }
                        } else {
                            Text(content: tr! { "zh-Hans" => "未在播放", "en" => "Not Playing" }, style: callout, emphasis: secondary, lines: 1)
                        }
                        Spacer
                        if app.current_id != 0 {
                            fm_dislike_button(app: app)
                            like_button(app: app)
                        }
                        bar_time(app: app)
                    }
                    bar_slider(app: app)
                }
            }
            // A medium window, such as the unfolded iPhone Duo, leaves the
            // song too little room beside a volume: the system's own sets it.
            if !window.medium {
                Row(gap: 6, width: if app.mini_window_supported { 228 } else { 200 }, align: center) {
                    if app.volume < 1.0 {
                        IconButton(id: unmute, icon: "speaker.slash.fill", font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "取消静音", "en" => "Unmute" }) => app.toggle_mute()
                    } else {
                        IconButton(id: mute, icon: "speaker.wave.2", font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "静音", "en" => "Mute" }) => app.toggle_mute()
                    }
                    Slider(id: volume, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }, label_hidden: true, current: app.volume, continuous: true, min: 0, max: 100, step: 1) => app.set_volume(app.volume)
                    Column(width: 36, align: trailing) {
                        Text(content: tr! { "zh-Hans" => "{value}%", "en" => "{value}%"; value: app.volume }, style: caption, emphasis: secondary, lines: 1)
                    }
                    if app.mini_window_supported {
                        IconButton(id: bar_mini, icon: "pip.enter", font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" }) => app.toggle_mini_window()
                    }
                }
            }
        }
    }
}

/// Where a cover will be once something plays.
#[component]
pub fn cover_placeholder(side: f64) -> impl View {
    ui! {
        Stack(variant: placeholder, width: side, height: side) {
            Stack(variant: quiet) {
                Label(title: tr! { "zh-Hans" => "未在播放", "en" => "Not Playing" }, icon: "music.note", display: icon, font_size: 16)
            }
        }
    }
}

/// The playing song over a phone's tabs, a press on it opens it; while
/// nothing plays, a place for it.
#[component]
pub fn mini_player(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Row(gap: 10, padding_x: 12, align: center) {
            if let Some(song) = app.current {
                Button(id: mini_open, label: tr! { "zh-Hans" => "正在播放：{name}", "en" => "Now playing: {name}"; name: song.name }, variant: bare, width: fill) {
                    Row(gap: 10, align: center) {
                        Stack(width: 32, height: 32) {
                            cover_placeholder(side: 32.0)
                            Image(source: song.cover, width: 32, height: 32, fit: cover, corner: 6)
                        }
                        Column(gap: 0, align: leading) {
                            Text(content: song.name, style: subheadline, lines: 1, font_family: app.track_font)
                            Text(content: song.artists, style: caption, emphasis: secondary, lines: 1, font_family: app.track_font)
                        }
                        Spacer
                    }
                } => draft.now.set(true)
            } else {
                Row(gap: 10, align: center) {
                    cover_placeholder(side: 32.0)
                    Text(content: tr! { "zh-Hans" => "未在播放", "en" => "Not Playing" }, style: subheadline, emphasis: secondary)
                    Spacer
                }
            }
            if app.playing {
                IconButton(id: mini_pause, icon: "pause.fill", font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
            } else {
                IconButton(id: mini_play, icon: "play.fill", font_size: 18, prominence: plain, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
            }
            IconButton(id: mini_next, icon: "forward.fill", font_size: 16, prominence: plain, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
        }
    }
}

/// What plays on a phone: where it is, the way through the queue, and the
/// switches between what shows in place of the cover.
#[component]
pub fn phone_controls(app: enji::Client, song: enji::Song, #[session] draft: MainDraft) -> impl View {
    ui! {
        Column(gap: if window.compact { 32 } else { 6 }, padding_x: 28, padding_y: 8) {
            Column(gap: 6) {
                phone_progress(app: app)
                Row(gap: 0, height: 52, align: center) {
                    Spacer
                    IconButton(id: phone_previous, icon: "backward.fill", height: 44, font_size: 28, prominence: plain, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
                    Spacer
                    if app.playing {
                        IconButton(id: phone_pause, icon: "pause.fill", height: 52, font_size: 42, prominence: plain, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                    } else {
                        IconButton(id: phone_play, icon: "play.fill", height: 52, font_size: 42, prominence: plain, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                    }
                    Spacer
                    IconButton(id: phone_next, icon: "forward.fill", height: 44, font_size: 28, prominence: plain, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
                    Spacer
                }
            }
            // What follows, and what shows in place of the cover.
            Row(gap: 0, height: if app.android { 48 } else if app.windows { 38 } else { 32 }, align: center) {
                mode_button(app: app)
                together_button(app: app)
                Spacer
                if app.panel_open && app.panel == Panel::Lyrics {
                    IconButton(id: phone_lyrics_on, icon: "quote.bubble.fill", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }) => app.toggle_panel(Panel::Lyrics)
                } else {
                    IconButton(id: phone_lyrics_off, icon: "quote.bubble", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }) => app.toggle_panel(Panel::Lyrics)
                }
                if app.current_id > 0 {
                    if app.netease && app.comments_enabled {
                        Spacer
                        if app.panel_open && app.panel == Panel::Comments {
                            IconButton(id: phone_comments_on, icon: "text.bubble.fill", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "评论区", "en" => "Comments" }) => app.toggle_panel(Panel::Comments)
                        } else {
                            IconButton(id: phone_comments_off, icon: "text.bubble", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "评论区", "en" => "Comments" }) => app.toggle_panel(Panel::Comments)
                        }
                    }
                    if app.netease && app.details_enabled {
                        Spacer
                        if app.panel_open && app.panel == Panel::Details {
                            IconButton(id: phone_details_on, icon: "info.circle.fill", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" }) => app.toggle_panel(Panel::Details)
                        } else {
                            IconButton(id: phone_details_off, icon: "info.circle", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" }) => app.toggle_panel(Panel::Details)
                        }
                    }
                    if song.file == "" || song.downloaded {
                        Spacer
                        if song.downloaded {
                            Stack(width: if app.android { 48 } else if app.windows { 38 } else { 32 }, height: if app.android { 48 } else if app.windows { 38 } else { 32 }, align: center, variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "在本地", "en" => "On This Device" }, icon: "folder", display: icon, font_size: 18)
                            }
                        } else {
                            IconButton(id: phone_download, icon: "arrow.down.circle", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain,
                                icon_progress: app.current_download,
                                label: tr! { "zh-Hans" => "下载", "en" => "Download" }) => app.download_current()
                        }
                    }
                }
                Spacer
                // iPhone keeps a popover 19 from each side of the screen and
                // Bern pads it by 16, which leaves 305 on the narrowest, 375 wide.
                Stack(width: if app.android { 48 } else if app.windows { 38 } else { 32 }, height: if app.android { 48 } else if app.windows { 38 } else { 32 }, align: center) {
                    PopoverButton(id: phone_queue, presented: draft.now_queue_open, label: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, icon: "list.bullet", font_size: 18, prominence: plain) {
                        queue_list(app: app, width: 300.0, active: draft.now_queue_open)
                    }
                }
            }
        }
    }
}

/// The playing song on a phone on its side: the cover, or the lyrics,
/// comments or details in its place, beside the song and its controls.
#[component]
pub fn side_now_playing(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Stack(appearance: dark) {
            if let Some(song) = app.current {
                Stack(under_bars: true) {
                    Canvas(label: song.name) {
                        Shape(kind: rect, fill: surface.canvas)
                        Shape(kind: rect, fill_from: song.cover)
                    }
                    if !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                        Image(source: song.cover, fit: cover, blur: 70)
                    }
                    Canvas(label: song.name) {
                        Shape(kind: rect, fill: surface.canvas, opacity: 0.4)
                    }
                }
                Row(gap: 8, padding_x: 12) {
                    Column(gap: 0, width: if app.panel_open { 400 } else { 340 }) {
                        if app.panel_open {
                            match app.panel {
                                Panel::Lyrics => { lyrics(app: app) }
                                Panel::Comments => { comments_panel(app: app) }
                                Panel::Details => { details_panel(app: app) }
                            }
                        } else {
                            Spacer
                            Row {
                                Spacer
                                side_now_cover(app: app, song: song)
                                Spacer
                            }
                            Spacer
                        }
                    }
                    Column(gap: 0) {
                        Row(gap: 10, padding_x: 28, padding_y: 8, align: center) {
                            Column(gap: 2, align: leading) {
                                Text(content: song.name, style: headline, lines: 1, font_family: app.track_font)
                                if app.netease && song.artist_id > 0 && song.artists != "" {
                                    Button(id: side_artists, label: song.artists, variant: bare, cursor: pointer) {
                                        Text(content: song.artists, style: subheadline, emphasis: secondary, lines: 1, font_family: app.track_font)
                                    } => app.open_current_artists()
                                } else {
                                    Text(content: song.artists, style: subheadline, emphasis: secondary, lines: 1, font_family: app.track_font)
                                }
                            }
                            Spacer
                            fm_dislike_button(app: app)
                            like_button(app: app)
                            sleep_timer_button(app: app)
                            if app.panel_open && app.panel == Panel::Lyrics {
                                lyric_display_button(app: app)
                            }
                            player_plugin_button(app: app, song: song)
                            IconButton(id: side_close_now, icon: "chevron.down", height: 36, font_size: 20, prominence: plain, label: tr! { "zh-Hans" => "收起", "en" => "Close" }) => draft.now.set(false)
                        }
                        Spacer
                        phone_controls(app: app, song: song)
                    }
                }
                Watch(value: true) => app.ensure_lyrics()
                Watch(value: app.scroll_tick) => draft.line.set(app.scroll_to)
                Watch(value: app.current_id) => draft.browsing.set(false)
            }
            // Android's Back closes it, as the button beside the song does.
            Shortcut(key: "escape", enabled: !(draft.now_queue_open && draft.queue_filter_open)) => draft.now.set(false)
        }
    }
}

#[component]
pub fn side_now_cover(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        Stack(nudge_key: app.cover_pulse_strong, nudge_scale: 1.055, nudge_motion: beat) {
            Stack(nudge_key: app.cover_pulse, nudge_scale: 1.035, nudge_motion: beat) {
                Stack(nudge_key: app.cover_pulse_soft, nudge_scale: 1.018, nudge_motion: beat) {
                    Image(source: "assets/cover-place.png", width: 280, height: 280, fit: cover, corner: 18)
                    if song.artwork.url != "" {
                        Progress
                    }
                    if song.cover.url != "" && song.cover.url != song.artwork.url {
                        Image(source: song.cover, width: 280, height: 280, fit: cover, corner: 18)
                    }
                    if song.artwork.url != "" {
                        if app.cover_glow && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                            Image(source: song.artwork, width: 280, height: 280, fit: cover, corner: 18, glow: 1.05, glow_opacity: 0.22)
                        } else {
                            Image(source: song.artwork, width: 280, height: 280, fit: cover, corner: 18)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn phone_now_cover(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        Stack(nudge_key: app.cover_pulse_strong, nudge_scale: 1.055, nudge_motion: beat) {
            Stack(nudge_key: app.cover_pulse, nudge_scale: 1.035, nudge_motion: beat) {
                Stack(nudge_key: app.cover_pulse_soft, nudge_scale: 1.018, nudge_motion: beat) {
                    Canvas {}
                    Image(source: "assets/cover-place.png", aspect: 1, fit: cover, corner: 18)
                    // Only while a picture is coming: a song
                    // without one keeps the place.
                    if song.artwork.url != "" {
                        Progress
                    }
                    if song.cover.url != "" && song.cover.url != song.artwork.url {
                        Image(source: song.cover, aspect: 1, fit: cover, corner: 18)
                    }
                    if song.artwork.url != "" {
                        if app.cover_glow && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                            Image(source: song.artwork, aspect: 1, fit: cover, corner: 18, glow: 1.05, glow_opacity: 0.22)
                        } else {
                            Image(source: song.artwork, aspect: 1, fit: cover, corner: 18)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn phone_cover_lyric_now(app: enji::Client) -> impl View {
    ui! {
        Text(content: app.lyric_now, ruby: if app.show_furigana { app.lyric_now_ruby } else { "" }, style: callout, bold: true, lines: 1, lit: app.lyric_lit, lit_path: app.lyric_now_path, lit_clock: app.lyric_clock, lit_since: app.lyric_since, font_family: app.lyric_font)
    }
}

#[component]
pub fn now_cover(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        Stack(nudge_key: app.cover_pulse_strong, nudge_scale: 1.055, nudge_motion: beat) {
            Stack(nudge_key: app.cover_pulse, nudge_scale: 1.035, nudge_motion: beat) {
                Stack(nudge_key: app.cover_pulse_soft, nudge_scale: 1.018, nudge_motion: beat) {
                    Canvas(width: if app.android { 340 } else { 400 }, height: if app.android { 340 } else { 400 }) {
                        Shape(kind: rounded, corner: 20, fill: fill.subtle)
                    }
                    // Only while a picture is coming: a song without
                    // one keeps the place.
                    if song.artwork.url != "" {
                        Progress
                    } else {
                        Image(source: "assets/cover-place.png", width: if app.android { 340 } else { 400 }, height: if app.android { 340 } else { 400 }, fit: cover, corner: 20)
                    }
                    if song.cover.url != "" && song.cover.url != song.artwork.url {
                        Image(source: song.cover, width: if app.android { 340 } else { 400 }, height: if app.android { 340 } else { 400 }, fit: cover, corner: 20)
                    }
                    if song.artwork.url != "" {
                        if app.cover_glow && !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                            Image(source: song.artwork, width: if app.android { 340 } else { 400 }, height: if app.android { 340 } else { 400 }, fit: cover, corner: 20, glow: 1.05, glow_opacity: 0.22)
                        } else {
                            Image(source: song.artwork, width: if app.android { 340 } else { 400 }, height: if app.android { 340 } else { 400 }, fit: cover, corner: 20)
                        }
                    }
                }
            }
        }
    }
}

/// The playing song filling a phone: the cover large, or in its place the
/// lyrics, comments or details under a small one; the controls below, the
/// switches between them at the bottom.
#[component]
pub fn phone_now_playing(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Stack(appearance: dark) {
            if let Some(song) = app.current {
                // The cover blurred to the screen's edges, the controls within
                // the status bar and the home indicator.
                Stack(under_bars: true) {
                    Canvas(label: song.name) {
                        Shape(kind: rect, fill: surface.canvas)
                        Shape(kind: rect, fill_from: song.cover)
                    }
                    if !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                        Image(source: song.cover, fit: cover, blur: 70)
                    }
                    Canvas(label: song.name) {
                        Shape(kind: rect, fill: surface.canvas, opacity: 0.4)
                    }
                }
                Column(gap: 0) {
                    Row(gap: 4, padding_x: 16, padding_y: 4, align: center) {
                        IconButton(id: phone_close_now, icon: "chevron.down", height: 36, font_size: 20, prominence: plain, label: tr! { "zh-Hans" => "收起", "en" => "Close" }) => draft.now.set(false)
                        Spacer
                        sleep_timer_button(app: app)
                        if app.panel_open && app.panel == Panel::Lyrics {
                            lyric_display_button(app: app)
                        }
                        player_plugin_button(app: app, song: song)
                    }
                    if app.panel_open {
                        Row(gap: 12, padding_x: 24, padding_y: 8, align: center) {
                            Button(id: phone_cover, label: tr! { "zh-Hans" => "封面", "en" => "Cover" }, variant: bare) {
                                Image(source: song.cover, width: 52, height: 52, fit: cover, corner: 8)
                            } => app.toggle_panel(app.panel)
                            Column(gap: 2, align: leading) {
                                Text(content: song.name, style: headline, lines: 1, font_family: app.track_font)
                                if app.netease && song.artist_id > 0 && song.artists != "" {
                                    Button(id: phone_panel_artists, label: song.artists, variant: bare, cursor: pointer) {
                                        Text(content: song.artists, style: subheadline, emphasis: secondary, lines: 1, font_family: app.track_font)
                                    } => app.open_current_artists()
                                } else {
                                    Text(content: song.artists, style: subheadline, emphasis: secondary, lines: 1, font_family: app.track_font)
                                }
                            }
                            Spacer
                            fm_dislike_button(app: app)
                            like_button(app: app)
                        }
                        // The rest of the height, between the song and the
                        // controls.
                        match app.panel {
                            Panel::Lyrics => { lyrics(app: app) }
                            Panel::Comments => { comments_panel(app: app) }
                            Panel::Details => { details_panel(app: app) }
                        }
                    } else {
                        // The cover keeps its available size; only the free
                        // space around it changes its distribution.
                        Column(gap: 0, padding_x: 28, align: center) {
                            Spacer
                            // A spinner on the cover's place until a picture of
                            // it comes, the small one first, then the sharp one.
                            // The place is a square picture as the cover is: on
                            // a screen wider than its height leaves, such as the
                            // unfolded iPhone Duo held upright, the cover is
                            // narrower than the column, and so is its place.
                            // The empty canvas spans the column, so both stand
                            // in its middle.
                            // A plugin's pulses give it a nudge each, as strong as they are.
                            Row(gap: 0, align: center) {
                                Spacer
                                phone_now_cover(app: app, song: song)
                                Spacer
                            }
                            Spacer
                        }
                        Column(gap: 4, padding_x: 28, align: leading) {
                            Row(gap: 10, align: center) {
                                Text(content: song.name, style: title2, bold: true, lines: 1, font_family: app.track_font)
                                Spacer
                                fm_dislike_button(app: app)
                                like_button(app: app)
                            }
                            if app.netease && song.artist_id > 0 && song.artists != "" {
                                Button(id: phone_cover_artists, label: song.artists, variant: bare, cursor: pointer) {
                                    Text(content: song.artists, style: headline, emphasis: secondary, lines: 1, font_family: app.track_font)
                                } => app.open_current_artists()
                            } else {
                                Text(content: song.artists, style: headline, emphasis: secondary, lines: 1, font_family: app.track_font)
                            }
                            song_note(app: app)
                            // Two rows only: the current line and its translation,
                            // or the next line when no translation is shown.
                            // Keep room for readings without stealing a whole
                            // paragraph's height from the cover.
                            if app.cover_lyrics {
                                Column(gap: 2, padding_y: 4, height: 68, align: leading) {
                                    if app.lyric_now != "" {
                                        // Bottom-aligned slots keep both baselines
                                        // steady when readings appear or disappear.
                                        Stack(height: 32, align: bottom_leading) {
                                            if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) {
                                                Text(content: app.lyric_now, style: callout, bold: true, lines: 1, font_family: app.lyric_font)
                                            } else {
                                                phone_cover_lyric_now(app: app)
                                            }
                                        }
                                        Stack(height: 24, align: bottom_leading) {
                                            if app.show_translation && app.lyric_now_translation != "" {
                                                Text(content: app.lyric_now_translation, style: footnote, emphasis: secondary, lines: 1, font_family: app.lyric_font)
                                            } else if app.lyric_next != "" {
                                                if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) {
                                                    Text(content: app.lyric_next, style: footnote, emphasis: tertiary, lines: 1, font_family: app.lyric_font)
                                                } else {
                                                    Text(content: app.lyric_next, ruby: if app.show_furigana { app.lyric_next_ruby } else { "" }, style: footnote, emphasis: tertiary, lines: 1, font_family: app.lyric_font)
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    phone_controls(app: app, song: song)
                }
                Watch(value: true) => app.ensure_lyrics()
                Watch(value: app.scroll_tick) => draft.line.set(app.scroll_to)
                Watch(value: app.current_id) => draft.browsing.set(false)
            }
            // Android's Back closes it, as the button at its top does.
            Shortcut(key: "escape", enabled: !(draft.now_queue_open && draft.queue_filter_open)) => draft.now.set(false)
        }
    }
}

/// The playing song over the window: its cover lit under the pointer, the
/// controls under it, and the lyrics beside it standing at the sung line.
#[component]
pub fn now_playing(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Stack(appearance: dark, under_bars: true) {
            if let Some(song) = app.current {
                // Opaque while a new cover loads, so the page never shows
                // through.
                Canvas(label: song.name) {
                    Shape(kind: rect, fill: surface.canvas)
                    Shape(kind: rect, fill_from: song.cover)
                }
                // Covering the window whatever its shape.
                if !(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
                    Image(source: song.cover, fit: cover, blur: 90)
                }
                Canvas(label: song.name) {
                    Shape(kind: rect, fill: surface.canvas, opacity: 0.4)
                }
                // Each part a layer of its own: a layer is as tall as the
                // window, so the lyrics scroll within it. On wide desktop
                // screens the two-column stage caps at 1320pt and stays
                // centered within the full-bleed backdrop.
                Row(gap: if window.large { 72 } else { 48 }, padding_x: if window.large { 64 } else { 48 }, max_width: 1320, align: center) {
                    Column(gap: 18, width: if app.android { 340 } else { 400 }) {
                        // A spinner on the cover's place until a picture of it
                        // comes: the small cover, often loaded already for the
                        // lists and the player bar, then the sharp one over it.
                        // A plugin's pulses give it a nudge each, as strong as they are.
                        now_cover(app: app, song: song)
                        Column(gap: 4, align: leading) {
                            Row(gap: 10, align: center) {
                                Text(content: song.name, style: title, lines: 2, font_family: app.track_font)
                                Spacer
                                fm_dislike_button(app: app)
                                like_button(app: app)
                            }
                            if app.netease && song.artist_id > 0 && song.artists != "" {
                                Button(id: now_artists, label: song.artists, variant: bare, cursor: pointer) {
                                    Text(content: song.artists, style: headline, emphasis: secondary, lines: 1, font_family: app.track_font)
                                } => app.open_current_artists()
                            } else {
                                Text(content: song.artists, style: headline, emphasis: secondary, lines: 1, font_family: app.track_font)
                            }
                            song_note(app: app)
                        }
                        now_progress(app: app)
                        Row(gap: 32, align: center) {
                            Spacer
                            IconButton(id: now_previous, icon: "backward.fill", font_size: 24, prominence: plain, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
                            if app.playing {
                                IconButton(id: now_pause, icon: "pause.fill", font_size: 40, prominence: plain, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                            } else {
                                IconButton(id: now_play, icon: "play.fill", font_size: 40, prominence: plain, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                            }
                            IconButton(id: now_next, icon: "forward.fill", font_size: 24, prominence: plain, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
                            Spacer
                        }
                        // What follows, and what shows beside the cover.
                        Row(gap: if app.android { 0 } else if app.windows { 6 } else { 16 }, height: if app.android { 48 } else if app.windows { 38 } else { 32 }, align: center) {
                            Spacer
                            mode_button(app: app)
                            together_button(app: app)
                            if app.panel == Panel::Lyrics {
                                IconButton(id: lyrics_on, icon: "quote.bubble.fill", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }) => app.show_panel(Panel::Lyrics)
                            } else {
                                IconButton(id: lyrics_off, icon: "quote.bubble", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }) => app.show_panel(Panel::Lyrics)
                            }
                            if app.current_id > 0 {
                                if app.netease && app.comments_enabled {
                                    if app.panel == Panel::Comments {
                                        IconButton(id: comments_on, icon: "text.bubble.fill", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "评论区", "en" => "Comments" }) => app.show_panel(Panel::Comments)
                                    } else {
                                        IconButton(id: comments_off, icon: "text.bubble", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "评论区", "en" => "Comments" }) => app.show_panel(Panel::Comments)
                                    }
                                }
                                if app.netease && app.details_enabled {
                                    if app.panel == Panel::Details {
                                        IconButton(id: details_on, icon: "info.circle.fill", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" }) => app.show_panel(Panel::Details)
                                    } else {
                                        IconButton(id: details_off, icon: "info.circle", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" }) => app.show_panel(Panel::Details)
                                    }
                                }
                                if song.file == "" || song.downloaded {
                                    if song.downloaded {
                                        Stack(width: if app.android { 48 } else if app.windows { 38 } else { 32 }, height: if app.android { 48 } else if app.windows { 38 } else { 32 }, align: center, variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "在本地", "en" => "On This Device" }, icon: "folder", display: icon, font_size: 18)
                                        }
                                    } else {
                                        IconButton(id: now_download, icon: "arrow.down.circle", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain,
                                            icon_progress: app.current_download,
                                            label: tr! { "zh-Hans" => "下载", "en" => "Download" }) => app.download_current()
                                    }
                                }
                            }
                            if app.desktop_lyrics_supported {
                                if app.desktop_lyrics {
                                    IconButton(id: desktop_lyrics_on, icon: "captions.bubble.fill", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "关闭桌面歌词", "en" => "Hide Desktop Lyrics" }) => app.set_desktop_lyrics(false)
                                } else {
                                    IconButton(id: desktop_lyrics_off, icon: "captions.bubble", height: if app.android { 48 } else if app.windows { 38 } else { 32 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" }) => app.set_desktop_lyrics(true)
                                }
                            }
                            Stack(width: if app.android { 48 } else if app.windows { 38 } else { 32 }, height: if app.android { 48 } else if app.windows { 38 } else { 32 }, align: center) {
                                PopoverButton(id: now_queue, presented: draft.now_queue_open, label: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, icon: "list.bullet", font_size: 18, prominence: plain) {
                                    queue_list(app: app, width: 380.0, active: draft.now_queue_open)
                                }
                            }
                            Spacer
                        }
                    }
                    // All the width beside the cover, whatever the lines,
                    // which wrap in it, so the cover never moves; as tall as
                    // the window, so lines leave it only at its edges.
                    Column(gap: 0) {
                        Row(gap: 0) { Spacer }
                        match app.panel {
                            Panel::Lyrics => { lyrics(app: app) }
                            Panel::Comments => { comments_panel(app: app) }
                            Panel::Details => { details_panel(app: app) }
                        }
                    }
                }
                // Clear of the window's own buttons, which stay over the layer,
                // and on iOS/Android of the status bar (see `Row.close_now`).
                // On Windows and Linux the window buttons occupy the top
                // trailing corner, so the player's own top controls sit at the
                // top leading corner instead.
                Column(gap: 0) {
                    if app.windows || app.linux {
                        Row(variant: close_now, gap: 6, align: center) {
                            now_close_button()
                            sleep_timer_button(app: app)
                            if app.panel == Panel::Lyrics {
                                lyric_display_button(app: app)
                            }
                            player_plugin_button(app: app, song: song)
                            Spacer
                        }
                    } else {
                        Row(variant: close_now, gap: 6, align: center) {
                            Spacer
                            sleep_timer_button(app: app)
                            if app.panel == Panel::Lyrics {
                                lyric_display_button(app: app)
                            }
                            player_plugin_button(app: app, song: song)
                            now_close_button()
                        }
                    }
                    Spacer
                }
                Watch(value: true) => app.ensure_lyrics()
                Watch(value: app.scroll_tick) => draft.line.set(app.scroll_to)
                Watch(value: app.current_id) => draft.browsing.set(false)
                Shortcut(key: "escape", enabled: !(draft.now_queue_open && draft.queue_filter_open)) => draft.now.set(false)
                Shortcut(key: app.keys.lyric_larger, enabled: app.panel == Panel::Lyrics) => app.step_lyric_size(true)
                Shortcut(key: app.keys.lyric_smaller, enabled: app.panel == Panel::Lyrics) => app.step_lyric_size(false)
                Shortcut(key: app.keys.lyric_reset, enabled: app.panel == Panel::Lyrics) => app.set_lyric_size(LyricSize::Standard)
            }
        }
    }
}

#[component]
pub fn now_close_button(#[session] draft: MainDraft) -> impl View {
    ui! {
        IconButton(id: close_now, icon: "chevron.down", height: 36, font_size: 20, prominence: plain, label: tr! { "zh-Hans" => "收起", "en" => "Close" }) => draft.now.set(false)
    }
}

#[component]
pub fn lyric_display_button(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        PopoverButton(
            id: now_lyric_display,
            presented: draft.lyric_display_open,
            label: tr! { "zh-Hans" => "歌词显示", "en" => "Lyrics Display" },
            icon: "textformat.size",
            height: 36,
            font_size: 18,
            prominence: plain,
        ) {
            lyric_display_popover(app: app)
        }
    }
}

#[component]
pub fn lyric_display_popover(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 12, padding: 14, width: 276) {
            Picker(
                id: now_lyric_size,
                label: tr! { "zh-Hans" => "歌词字号", "en" => "Lyric Size" },
                label_hidden: true,
                selected: app.lyric_size,
                style: segmented,
            ) => app.set_lyric_size(app.lyric_size)
            Picker(
                id: now_lyric_align,
                label: tr! { "zh-Hans" => "歌词对齐", "en" => "Lyric Alignment" },
                label_hidden: true,
                selected: app.lyric_align,
                style: segmented,
            ) => app.set_lyric_align(app.lyric_align)
        }
    }
}

#[component]
pub fn sleep_timer_button(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Row(gap: 2, align: center) {
            PopoverButton(
                id: now_sleep_timer,
                presented: draft.sleep_timer_open,
                label: tr! { "zh-Hans" => "定时关闭", "en" => "Sleep Timer" },
                icon: "moon",
                height: 36,
                font_size: 18,
                prominence: plain,
            ) {
                sleep_timer_popover(app: app)
            }
            if app.sleep_timer_active {
                Stack(variant: tint) {
                    if app.sleep_timer_end_of_track {
                        Label(
                            title: tr! { "zh-Hans" => "播完当前歌曲", "en" => "End of Track" },
                            icon: "circle.fill",
                            display: icon,
                            font_size: 6,
                        )
                    } else {
                        Text(content: app.sleep_timer_countdown, style: caption, bold: true, lines: 1)
                    }
                }
            }
        }
    }
}

#[component]
pub fn sleep_timer_popover(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Column(gap: 8, padding: 12, width: 248) {
            if app.sleep_timer_active {
                Row(gap: 8, padding_x: 6, padding_y: 2, align: center) {
                    Stack(variant: tint) {
                        if app.sleep_timer_end_of_track {
                            Text(content: tr! { "zh-Hans" => "播完当前歌曲", "en" => "End of Track" }, style: subheadline, bold: true, lines: 1)
                        } else {
                            Text(content: app.sleep_timer_countdown, style: headline, bold: true, lines: 1)
                        }
                    }
                    Spacer
                    Button(
                        id: sleep_timer_off,
                        label: tr! { "zh-Hans" => "关闭", "en" => "Off" },
                        prominence: plain,
                    ) => app.clear_sleep_timer()
                }
                Divider
            }
            Column(gap: 2) {
                Button(id: sleep_timer_15, label: tr! { "zh-Hans" => "15 分钟", "en" => "15 Minutes" }, variant: row, width: fill) {
                    Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                        Text(content: tr! { "zh-Hans" => "15 分钟", "en" => "15 Minutes" }, lines: 1)
                        Spacer
                        if app.sleep_timer_active && !app.sleep_timer_end_of_track && app.sleep_timer_minutes == 15 {
                            Stack(variant: tint) {
                                Label(title: tr! { "zh-Hans" => "已选中", "en" => "Selected" }, icon: "checkmark", display: icon, font_size: 13)
                            }
                        }
                    }
                } => app.set_sleep_timer(15)
                Button(id: sleep_timer_30, label: tr! { "zh-Hans" => "30 分钟", "en" => "30 Minutes" }, variant: row, width: fill) {
                    Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                        Text(content: tr! { "zh-Hans" => "30 分钟", "en" => "30 Minutes" }, lines: 1)
                        Spacer
                        if app.sleep_timer_active && !app.sleep_timer_end_of_track && app.sleep_timer_minutes == 30 {
                            Stack(variant: tint) {
                                Label(title: tr! { "zh-Hans" => "已选中", "en" => "Selected" }, icon: "checkmark", display: icon, font_size: 13)
                            }
                        }
                    }
                } => app.set_sleep_timer(30)
                Button(id: sleep_timer_45, label: tr! { "zh-Hans" => "45 分钟", "en" => "45 Minutes" }, variant: row, width: fill) {
                    Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                        Text(content: tr! { "zh-Hans" => "45 分钟", "en" => "45 Minutes" }, lines: 1)
                        Spacer
                        if app.sleep_timer_active && !app.sleep_timer_end_of_track && app.sleep_timer_minutes == 45 {
                            Stack(variant: tint) {
                                Label(title: tr! { "zh-Hans" => "已选中", "en" => "Selected" }, icon: "checkmark", display: icon, font_size: 13)
                            }
                        }
                    }
                } => app.set_sleep_timer(45)
                Button(id: sleep_timer_60, label: tr! { "zh-Hans" => "60 分钟", "en" => "60 Minutes" }, variant: row, width: fill) {
                    Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                        Text(content: tr! { "zh-Hans" => "60 分钟", "en" => "60 Minutes" }, lines: 1)
                        Spacer
                        if app.sleep_timer_active && !app.sleep_timer_end_of_track && app.sleep_timer_minutes == 60 {
                            Stack(variant: tint) {
                                Label(title: tr! { "zh-Hans" => "已选中", "en" => "Selected" }, icon: "checkmark", display: icon, font_size: 13)
                            }
                        }
                    }
                } => app.set_sleep_timer(60)
                Button(id: sleep_timer_end_of_track, label: tr! { "zh-Hans" => "播完当前歌曲", "en" => "End of Track" }, variant: row, width: fill) {
                    Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                        Text(content: tr! { "zh-Hans" => "播完当前歌曲", "en" => "End of Track" }, lines: 1)
                        Spacer
                        if app.sleep_timer_active && app.sleep_timer_end_of_track {
                            Stack(variant: tint) {
                                Label(title: tr! { "zh-Hans" => "已选中", "en" => "Selected" }, icon: "checkmark", display: icon, font_size: 13)
                            }
                        }
                    }
                } => app.set_sleep_timer_end_of_track()
            }
            if !window.tv {
                Divider
                Row(gap: 8, align: center) {
                    TextInput(
                        id: sleep_timer_minutes,
                        label: tr! { "zh-Hans" => "自定义分钟", "en" => "Minutes" },
                        label_hidden: true,
                        value: draft.sleep_timer_custom,
                        prompt: tr! { "zh-Hans" => "自定义分钟", "en" => "Minutes" },
                        submit: clear,
                    ) => app.set_sleep_timer_custom(draft.sleep_timer_custom)
                    Button(
                        id: sleep_timer_apply,
                        label: tr! { "zh-Hans" => "设定", "en" => "Set" },
                        enabled: draft.sleep_timer_custom != "",
                        clears: draft.sleep_timer_custom,
                    ) => app.set_sleep_timer_custom(draft.sleep_timer_custom)
                }
            }
        }
    }
}

#[component]
pub fn lyric_line_button(app: enji::Client, line: LyricLine) -> impl View {
    ui! {
        if line.translated && line.translation != "" {
            Button(id: lyric_translated, label: line.text, variant: lyric) {
                lyric_line_content(app: app, line: line)
                ContextMenu {
                    MenuItem(id: lyric_copy_original, label: tr! { "zh-Hans" => "复制歌词原文", "en" => "Copy Lyric" }, icon: "square.on.square", enabled: line.text != "") => app.copy_text(CopyKind::LyricText, line.text)
                    MenuItem(id: lyric_copy_translation, label: tr! { "zh-Hans" => "复制歌词翻译", "en" => "Copy Translation" }, icon: "square.on.square") => app.copy_text(CopyKind::LyricTranslation, line.translation)
                }
            } => app.seek_line(line.key)
        } else {
            Button(id: lyric, label: line.text, variant: lyric) {
                lyric_line_content(app: app, line: line)
                ContextMenu {
                    MenuItem(id: lyric_copy_only, label: tr! { "zh-Hans" => "复制歌词原文", "en" => "Copy Lyric" }, icon: "square.on.square", enabled: line.text != "") => app.copy_text(CopyKind::LyricText, line.text)
                }
            } => app.seek_line(line.key)
        }
    }
}

/// Isolated so only the single active lyric line subscribes to live
/// word-lighting fields (`lyric_lit`, `lyric_clock`, `lyric_since`).
#[component]
pub fn lyric_current_text(app: enji::Client, line: LyricLine) -> impl View {
    ui! {
        if window.watch || app.lyric_align == LyricAlign::Leading {
            Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, lit: app.lyric_lit, lit_path: line.word_path, lit_clock: app.lyric_clock, lit_since: app.lyric_since, style: title2, font_size: if window.watch { 17 } else if window.compact { app.lyric_metrics.compact_current } else { app.lyric_metrics.desktop_current }, bold: true, align: leading, animate: smooth, font_family: app.lyric_font)
        } else if app.lyric_align == LyricAlign::Center {
            Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, lit: app.lyric_lit, lit_path: line.word_path, lit_clock: app.lyric_clock, lit_since: app.lyric_since, style: title2, font_size: if window.compact { app.lyric_metrics.compact_current } else { app.lyric_metrics.desktop_current }, bold: true, align: center, animate: smooth, font_family: app.lyric_font)
        } else {
            Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, lit: app.lyric_lit, lit_path: line.word_path, lit_clock: app.lyric_clock, lit_since: app.lyric_since, style: title2, font_size: if window.compact { app.lyric_metrics.compact_current } else { app.lyric_metrics.desktop_current }, bold: true, align: trailing, animate: smooth, font_family: app.lyric_font)
        }
    }
}

#[component]
pub fn lyric_line_content(app: enji::Client, line: LyricLine) -> impl View {
    ui! {
        if window.watch || app.lyric_align == LyricAlign::Leading {
            Column(
                gap: 4,
                padding_x: if window.watch { 8 } else { 14 },
                padding_y: if window.watch { 6 } else { app.lyric_metrics.padding_y },
                align: leading,
                blur: if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) { 0.0 } else { line.blur },
                animate: smooth,
            ) {
                if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) {
                    if line.current {
                        Text(content: line.text, style: title2, font_size: if window.watch { 17 } else if window.compact { app.lyric_metrics.compact_current } else { app.lyric_metrics.desktop_current }, bold: true, align: leading, font_family: app.lyric_font)
                    } else {
                        Text(content: line.text, style: title2, font_size: if window.watch { 13 } else if window.compact { app.lyric_metrics.compact_other } else { app.lyric_metrics.desktop_other }, emphasis: secondary, align: leading, font_family: app.lyric_font)
                    }
                } else if line.current {
                    lyric_current_text(app: app, line: line)
                } else {
                    Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, style: title2, font_size: if window.watch { 13 } else if window.compact { app.lyric_metrics.compact_other } else { app.lyric_metrics.desktop_other }, bold: false, align: leading, animate: smooth, font_family: app.lyric_font)
                }
                if line.translated && app.show_translation {
                    Text(content: line.translation, font_size: if window.watch { 11 } else if window.compact { app.lyric_metrics.compact_tr } else if line.current { app.lyric_metrics.desktop_tr_current } else { app.lyric_metrics.desktop_tr_other }, emphasis: secondary, align: leading, animate: smooth, font_family: app.lyric_font)
                }
            }
        } else if app.lyric_align == LyricAlign::Center {
            Column(
                gap: 4,
                padding_x: 14,
                padding_y: app.lyric_metrics.padding_y,
                align: center,
                blur: if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) { 0.0 } else { line.blur },
                animate: smooth,
            ) {
                if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) {
                    if line.current {
                        Text(content: line.text, style: title2, font_size: if window.compact { app.lyric_metrics.compact_current } else { app.lyric_metrics.desktop_current }, bold: true, align: center, font_family: app.lyric_font)
                    } else {
                        Text(content: line.text, style: title2, font_size: if window.compact { app.lyric_metrics.compact_other } else { app.lyric_metrics.desktop_other }, emphasis: secondary, align: center, font_family: app.lyric_font)
                    }
                } else if line.current {
                    lyric_current_text(app: app, line: line)
                } else {
                    Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, style: title2, font_size: if window.compact { app.lyric_metrics.compact_other } else { app.lyric_metrics.desktop_other }, bold: false, align: center, animate: smooth, font_family: app.lyric_font)
                }
                if line.translated && app.show_translation {
                    Text(content: line.translation, font_size: if window.compact { app.lyric_metrics.compact_tr } else if line.current { app.lyric_metrics.desktop_tr_current } else { app.lyric_metrics.desktop_tr_other }, emphasis: secondary, align: center, animate: smooth, font_family: app.lyric_font)
                }
            }
        } else {
            Column(
                gap: 4,
                padding_x: 14,
                padding_y: app.lyric_metrics.padding_y,
                align: trailing,
                blur: if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) { 0.0 } else { line.blur },
                animate: smooth,
            ) {
                if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) {
                    if line.current {
                        Text(content: line.text, style: title2, font_size: if window.compact { app.lyric_metrics.compact_current } else { app.lyric_metrics.desktop_current }, bold: true, align: trailing, font_family: app.lyric_font)
                    } else {
                        Text(content: line.text, style: title2, font_size: if window.compact { app.lyric_metrics.compact_other } else { app.lyric_metrics.desktop_other }, emphasis: secondary, align: trailing, font_family: app.lyric_font)
                    }
                } else if line.current {
                    lyric_current_text(app: app, line: line)
                } else {
                    Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, style: title2, font_size: if window.compact { app.lyric_metrics.compact_other } else { app.lyric_metrics.desktop_other }, bold: false, align: trailing, animate: smooth, font_family: app.lyric_font)
                }
                if line.translated && app.show_translation {
                    Text(content: line.translation, font_size: if window.compact { app.lyric_metrics.compact_tr } else if line.current { app.lyric_metrics.desktop_tr_current } else { app.lyric_metrics.desktop_tr_other }, emphasis: secondary, align: trailing, animate: smooth, font_family: app.lyric_font)
                }
            }
        }
    }
}

/// The lyrics with the sung line a third of the way down, larger and bold,
/// or as near as the first and last lines let it. Beside it the lines are a
/// little blurred, towards the edges more; scrolled by hand, none is, until
/// the engine brings them back.
#[component]
pub fn lyrics(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        if app.has_lyrics {
            ScrollView(scroll_to: app.scroll_to, scroll_key: app.scroll_tick, anchor: 0.35, browsing: draft.browsing, indicators: hidden) {
                if window.watch || app.lyric_align == LyricAlign::Leading {
                    Column(gap: 4, align: leading, padding_x: if window.watch { 12 } else if window.compact { 10 } else { 0 }, padding_y: if window.watch { 16 } else if window.compact { 40 } else { 88 }) {
                        Row(gap: 0) { Spacer }
                        ForEach(items: app.lyrics, key: key) |line| {
                            lyric_line_button(app: app, line: line)
                        }
                        // Room under the last lines, so they too can come up to
                        // the sung line's place.
                        Column(height: if window.watch { 96 } else { 460 }) {
                            Spacer
                        }
                    }
                } else if app.lyric_align == LyricAlign::Center {
                    Column(gap: 4, align: center, padding_x: if window.compact { 10 } else { 0 }, padding_y: if window.compact { 40 } else { 88 }) {
                        Row(gap: 0) { Spacer }
                        ForEach(items: app.lyrics, key: key) |line| {
                            lyric_line_button(app: app, line: line)
                        }
                        Column(height: 460) {
                            Spacer
                        }
                    }
                } else {
                    Column(gap: 4, align: trailing, padding_x: if window.compact { 10 } else { 0 }, padding_y: if window.compact { 40 } else { 88 }) {
                        Row(gap: 0) { Spacer }
                        ForEach(items: app.lyrics, key: key) |line| {
                            lyric_line_button(app: app, line: line)
                        }
                        Column(height: 460) {
                            Spacer
                        }
                    }
                }
            }
            Watch(value: draft.browsing) => app.browse_lyrics(draft.browsing)
        } else if app.buffering {
            Column(gap: 0, padding_y: if window.watch { 24 } else { 88 }) {
                Row(gap: 0) {
                    loading_lines()
                    Spacer
                }
                Spacer
            }
        } else {
            // As wide as the lyrics would be, so the cover beside it stays
            // where it is.
            Column(gap: 0, padding_y: if window.watch { 24 } else { 88 }) {
                Row(gap: 0) {
                    if !window.watch && app.lyric_align != LyricAlign::Leading {
                        Spacer
                    }
                    Column(gap: 4, padding_x: 14, padding_y: 10) {
                        Text(content: tr! { "zh-Hans" => "暂无歌词", "en" => "No Lyrics" }, style: title2, font_size: if window.watch { 16 } else if window.compact { app.lyric_metrics.compact_current } else { app.lyric_metrics.desktop_current }, bold: true)
                    }
                    if window.watch || app.lyric_align != LyricAlign::Trailing {
                        Spacer
                    }
                }
                Spacer
            }
        }
    }
}

/// Where the lines will be while the song loads: bars as the lyrics are at
/// a song's start, the first the sung one, rising in turn.
#[component]
pub fn loading_lines() -> impl View {
    ui! {
        Column(gap: 4, padding_x: 14, stagger: 0.06) {
            Column(padding_y: 14, align: leading, appear: rise) {
                Skeleton(fraction: 0.78, max_width: 380, height: 24, shape: capsule, opacity: 0.5)
            }
            Column(padding_y: 14, align: leading, appear: rise) {
                Skeleton(fraction: 0.92, max_width: 390, height: 18, shape: capsule, opacity: 0.24)
            }
            Column(padding_y: 14, align: leading, appear: rise) {
                Skeleton(fraction: 0.64, max_width: 390, height: 18, shape: capsule, opacity: 0.24)
            }
            Column(padding_y: 14, align: leading, appear: rise) {
                Skeleton(fraction: 0.84, max_width: 390, height: 18, shape: capsule, opacity: 0.24)
            }
            Column(padding_y: 14, align: leading, appear: rise) {
                Skeleton(fraction: 0.72, max_width: 390, height: 18, shape: capsule, opacity: 0.16)
            }
            Column(padding_y: 14, align: leading, appear: rise) {
                Skeleton(fraction: 0.90, max_width: 390, height: 18, shape: capsule, opacity: 0.16)
            }
            Column(padding_y: 14, align: leading, appear: rise) {
                Skeleton(fraction: 0.58, max_width: 390, height: 18, shape: capsule, opacity: 0.16)
            }
        }
    }
}

/// The heart of the playing song.
#[component]
pub fn like_button(app: enji::Client) -> impl View {
    ui! {
        if app.current_id != 0 {
            if window.watch {
                watch_like_button(app: app)
            } else {
                Stack {
                    if app.current_liked {
                        IconButton(id: unlike, icon: "heart.fill", prominence: plain, label: tr! { "zh-Hans" => "取消喜欢", "en" => "Unlike" }, nudge: app.current_liked) => app.toggle_like()
                    } else {
                        IconButton(id: like, icon: "heart", prominence: plain, label: tr! { "zh-Hans" => "喜欢", "en" => "Like" }) => app.toggle_like()
                    }
                    ContextMenu {
                        MenuItem(id: like_add_to_playlist, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_current_playlist()
                        MenuItem(id: like_dislike, label: tr! { "zh-Hans" => "标为不喜欢", "en" => "Dislike" }, icon: "trash", enabled: app.netease && app.login == Login::In && app.current_id > 0) => app.dislike_current()
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_like_button(app: enji::Client) -> impl View {
    ui! {
        Stack {
            if app.current_liked {
                IconButton(id: unlike, icon: "heart.fill", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "取消喜欢", "en" => "Unlike" }, nudge: app.current_liked) => app.toggle_like()
            } else {
                IconButton(id: like, icon: "heart", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "喜欢", "en" => "Like" }) => app.toggle_like()
            }
            ContextMenu {
                MenuItem(id: watch_like_add_to_playlist, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_current_playlist()
                MenuItem(id: watch_like_dislike, label: tr! { "zh-Hans" => "标为不喜欢", "en" => "Dislike" }, icon: "trash", enabled: app.netease && app.login == Login::In && app.current_id > 0) => app.dislike_current()
            }
        }
    }
}

/// Dislike the current roaming track and move to the next one.
#[component]
pub fn fm_dislike_button(app: enji::Client) -> impl View {
    ui! {
        if app.fm && app.current_id > 0 {
            if window.watch {
                IconButton(id: watch_fm_dislike, icon: "trash", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "不喜欢", "en" => "Dislike" }) => app.fm_dislike()
            } else {
                IconButton(id: fm_dislike, icon: "trash", prominence: plain, label: tr! { "zh-Hans" => "不喜欢", "en" => "Dislike" }) => app.fm_dislike()
            }
        }
    }
}

/// What arrives once the song has loaded, under its artists. Its place is
/// there from the start, so nothing around it moves.
#[component]
pub fn song_note(app: enji::Client) -> impl View {
    ui! {
        Column(height: 18, align: leading) {
            if app.preview {
                Text(content: tr! { "zh-Hans" => "试听片段 · 完整版需要黑胶会员", "en" => "Preview · the full song is for members" }, style: caption, color: accent, lines: 1)
            } else if app.show_format && app.format != "" {
                Text(content: app.format, style: caption, emphasis: tertiary, lines: 1)
            }
        }
    }
}

/// Repeat all, repeat one or shuffle; a press goes to the next.
#[component]
pub fn mode_button(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_mode_button(app: app)
        } else {
            mode_choice(app: app)
        }
    }
}

#[component]
pub fn watch_mode_button(app: enji::Client) -> impl View {
    ui! {
        if app.fm {
            if app.mode == PlayMode::RepeatOne {
                IconButton(id: watch_fm_repeat_one, icon: "repeat.1", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
            } else {
                IconButton(id: watch_fm_repeat_all, icon: "repeat", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "顺序漫游", "en" => "Roaming" }) => app.next_mode()
            }
        } else {
            match app.mode {
                PlayMode::RepeatAll => {
                    IconButton(id: repeat_all, icon: "repeat", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "列表循环", "en" => "Repeat All" }) => app.next_mode()
                }
                PlayMode::RepeatOne => {
                    IconButton(id: repeat_one, icon: "repeat.1", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
                }
                PlayMode::Shuffle => {
                    IconButton(id: shuffle, icon: "shuffle", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }) => app.next_mode()
                }
                PlayMode::Heart => {
                    Stack(variant: tint) {
                        IconButton(id: heart, icon: "heart.fill", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" }) => app.next_mode()
                    }
                }
            }
        }
    }
}

/// What plays after the song, and the way to change that.
#[component]
pub fn mode_choice(app: enji::Client) -> impl View {
    ui! {
        if app.fm {
            if app.mode == PlayMode::RepeatOne {
                IconButton(id: fm_repeat_one, icon: "repeat.1", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
            } else {
                IconButton(id: fm_repeat_all, icon: "repeat", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "顺序漫游", "en" => "Roaming" }) => app.next_mode()
            }
        } else {
            match app.mode {
                PlayMode::RepeatAll => {
                    IconButton(id: repeat_all, icon: "repeat", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "列表循环", "en" => "Repeat All" }) => app.next_mode()
                }
                PlayMode::RepeatOne => {
                    IconButton(id: repeat_one, icon: "repeat.1", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
                }
                PlayMode::Shuffle => {
                    IconButton(id: shuffle, icon: "shuffle", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }) => app.next_mode()
                }
                PlayMode::Heart => {
                    Stack(variant: tint) {
                        IconButton(id: heart, icon: "heart.fill", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" }) => app.next_mode()
                    }
                }
            }
        }
    }
}

/// The play mode on a TV: a control as large as those beside it.
#[component]
pub fn tv_mode_button(app: enji::Client) -> impl View {
    ui! {
        tv_mode_choice(app: app)
    }
}

/// What plays after the song on a TV, and the way to change that.
#[component]
pub fn tv_mode_choice(app: enji::Client) -> impl View {
    ui! {
        if app.fm {
            if app.mode == PlayMode::RepeatOne {
                IconButton(id: tv_fm_repeat_one, icon: "repeat.1", font_size: 30, height: 84, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
            } else {
                IconButton(id: tv_fm_repeat_all, icon: "repeat", font_size: 30, height: 84, label: tr! { "zh-Hans" => "顺序漫游", "en" => "Roaming" }) => app.next_mode()
            }
        } else {
            match app.mode {
                PlayMode::RepeatAll => {
                    IconButton(id: tv_repeat_all, icon: "repeat", font_size: 30, height: 84, label: tr! { "zh-Hans" => "列表循环", "en" => "Repeat All" }) => app.next_mode()
                }
                PlayMode::RepeatOne => {
                    IconButton(id: tv_repeat_one, icon: "repeat.1", font_size: 30, height: 84, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
                }
                PlayMode::Shuffle => {
                    IconButton(id: tv_shuffle, icon: "shuffle", font_size: 30, height: 84, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }) => app.next_mode()
                }
                PlayMode::Heart => {
                    Stack(variant: tint) {
                        IconButton(id: tv_heart, icon: "heart.fill", font_size: 30, height: 84, label: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" }) => app.next_mode()
                    }
                }
            }
        }
    }
}

/// The same on a TV that counts half as many points across, as Android TV.
#[component]
pub fn tv_small_mode_button(app: enji::Client) -> impl View {
    ui! {
        tv_small_mode_choice(app: app)
    }
}

/// What plays after the song on a smaller TV, and the way to change that.
#[component]
pub fn tv_small_mode_choice(app: enji::Client) -> impl View {
    ui! {
        if app.fm {
            if app.mode == PlayMode::RepeatOne {
                IconButton(id: tv_fm_repeat_one_small, icon: "repeat.1", font_size: 18, height: 44, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
            } else {
                IconButton(id: tv_fm_repeat_all_small, icon: "repeat", font_size: 18, height: 44, label: tr! { "zh-Hans" => "顺序漫游", "en" => "Roaming" }) => app.next_mode()
            }
        } else {
            match app.mode {
                PlayMode::RepeatAll => {
                    IconButton(id: tv_repeat_all_small, icon: "repeat", font_size: 18, height: 44, label: tr! { "zh-Hans" => "列表循环", "en" => "Repeat All" }) => app.next_mode()
                }
                PlayMode::RepeatOne => {
                    IconButton(id: tv_repeat_one_small, icon: "repeat.1", font_size: 18, height: 44, label: tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" }) => app.next_mode()
                }
                PlayMode::Shuffle => {
                    IconButton(id: tv_shuffle_small, icon: "shuffle", font_size: 18, height: 44, label: tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" }) => app.next_mode()
                }
                PlayMode::Heart => {
                    Stack(variant: tint) {
                        IconButton(id: tv_heart_small, icon: "heart.fill", font_size: 18, height: 44, label: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" }) => app.next_mode()
                    }
                }
            }
        }
    }
}

/// What a TV's remote plays with: transport controls on the first row and
/// explicit panel / utility actions on the second row.
#[component]
pub fn tv_controls(app: enji::Client) -> impl View {
    ui! {
        Row(gap: 16, align: center) {
            tv_mode_button(app: app)
            IconButton(id: tv_previous, icon: "backward.end.fill", font_size: 30, height: 84, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
            if app.playing {
                IconButton(id: tv_pause, icon: "pause.fill", font_size: 30, height: 84, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }, default_focus: true) => app.toggle()
            } else {
                IconButton(id: tv_play, icon: "play.fill", font_size: 30, height: 84, label: tr! { "zh-Hans" => "播放", "en" => "Play" }, default_focus: true) => app.toggle()
            }
            IconButton(id: tv_next, icon: "forward.end.fill", font_size: 30, height: 84, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
            if app.fm && app.current_id > 0 {
                IconButton(id: tv_fm_dislike, icon: "trash", font_size: 30, height: 84, label: tr! { "zh-Hans" => "不喜欢", "en" => "Dislike" }) => app.fm_dislike()
            }
            if app.current_id != 0 {
                if app.current_liked {
                    Stack(variant: tint) {
                        IconButton(id: tv_unlike, icon: "heart.fill", font_size: 30, height: 84, label: tr! { "zh-Hans" => "取消喜欢", "en" => "Unlike" }) => app.toggle_like()
                    }
                } else {
                    IconButton(id: tv_like, icon: "heart", font_size: 30, height: 84, label: tr! { "zh-Hans" => "喜欢", "en" => "Like" }) => app.toggle_like()
                }
            }
        }
    }
}

#[component]
pub fn tv_small_controls(app: enji::Client) -> impl View {
    ui! {
        Row(gap: 8, align: center) {
            tv_small_mode_button(app: app)
            IconButton(id: tv_previous_small, icon: "backward.end.fill", font_size: 18, height: 44, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
            if app.playing {
                IconButton(id: tv_pause_small, icon: "pause.fill", font_size: 18, height: 44, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }, default_focus: true) => app.toggle()
            } else {
                IconButton(id: tv_play_small, icon: "play.fill", font_size: 18, height: 44, label: tr! { "zh-Hans" => "播放", "en" => "Play" }, default_focus: true) => app.toggle()
            }
            IconButton(id: tv_next_small, icon: "forward.end.fill", font_size: 18, height: 44, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
            if app.fm && app.current_id > 0 {
                IconButton(id: tv_fm_dislike_small, icon: "trash", font_size: 18, height: 44, label: tr! { "zh-Hans" => "不喜欢", "en" => "Dislike" }) => app.fm_dislike()
            }
            if app.current_id != 0 {
                if app.current_liked {
                    Stack(variant: tint) {
                        IconButton(id: tv_unlike_small, icon: "heart.fill", font_size: 18, height: 44, label: tr! { "zh-Hans" => "取消喜欢", "en" => "Unlike" }) => app.toggle_like()
                    }
                } else {
                    IconButton(id: tv_like_small, icon: "heart", font_size: 18, height: 44, label: tr! { "zh-Hans" => "喜欢", "en" => "Like" }) => app.toggle_like()
                }
            }
        }
    }
}

/// Secondary actions on TV Now Playing: panel switching (Lyrics / Queue / Comments)
/// and explicit actions (Add to Playlist, Sleep Timer, Listen Together, Plugins).
#[component]
pub fn tv_now_secondary_actions(
    app: enji::Client,
    song: enji::Song,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Flow(gap: if window.short { 8 } else { 12 }) {
            if draft.tv_panel == TvNowPanel::Lyrics {
                Button(id: tv_panel_lyrics_on, label: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }, icon: "quote.bubble.fill", prominence: prominent, shape: capsule, height: if window.short { 36 } else { 50 }) => draft.tv_panel.set(TvNowPanel::Lyrics)
            } else {
                Button(id: tv_panel_lyrics_off, label: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }, icon: "quote.bubble", shape: capsule, height: if window.short { 36 } else { 50 }) => draft.tv_panel.set(TvNowPanel::Lyrics)
            }
            if draft.tv_panel == TvNowPanel::Queue {
                Button(id: tv_panel_queue_on, label: tr! { "zh-Hans" => "列表", "en" => "Queue" }, icon: "list.bullet", prominence: prominent, shape: capsule, height: if window.short { 36 } else { 50 }) => draft.tv_panel.set(TvNowPanel::Queue)
            } else {
                Button(id: tv_panel_queue_off, label: tr! { "zh-Hans" => "列表", "en" => "Queue" }, icon: "list.bullet", shape: capsule, height: if window.short { 36 } else { 50 }) => draft.tv_panel.set(TvNowPanel::Queue)
            }
            if app.netease && app.comments_enabled && app.current_id > 0 {
                if draft.tv_panel == TvNowPanel::Comments {
                    Button(id: tv_panel_comments_on, label: tr! { "zh-Hans" => "评论", "en" => "Comments" }, icon: "text.bubble.fill", prominence: prominent, shape: capsule, height: if window.short { 36 } else { 50 }) => draft.tv_panel.set(TvNowPanel::Comments)
                } else {
                    Button(id: tv_panel_comments_off, label: tr! { "zh-Hans" => "评论", "en" => "Comments" }, icon: "text.bubble", shape: capsule, height: if window.short { 36 } else { 50 }) => draft.tv_panel.set(TvNowPanel::Comments)
                }
            }
            Menu(id: tv_now_more, label: tr! { "zh-Hans" => "更多", "en" => "More" }, icon: "ellipsis", style: icon, shape: capsule, height: if window.short { 36 } else { 50 }) {
                if app.current_id != 0 {
                    MenuItem(id: tv_now_add_playlist, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_current_playlist()
                }
                MenuItem(id: tv_now_sleep_timer, label: tr! { "zh-Hans" => "定时关闭…", "en" => "Sleep Timer…" }, icon: "moon") => draft.tv_sleep_timer_open.set(true)
                if app.login == Login::In && app.together {
                    MenuItem(id: tv_now_together, label: tr! { "zh-Hans" => "一起听…", "en" => "Listen Together…" }, icon: "headphones") => app.open_together()
                }
                if app.has_player_actions {
                    MenuItem(id: tv_now_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, true)
                }
            }
        }
    }
}

#[component]
pub fn tv_now_cover(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        Stack(nudge_key: app.cover_pulse_strong, nudge_scale: 1.055, nudge_motion: beat) {
            Stack(nudge_key: app.cover_pulse, nudge_scale: 1.035, nudge_motion: beat) {
                Stack(nudge_key: app.cover_pulse_soft, nudge_scale: 1.018, nudge_motion: beat) {
                    Image(source: song.artwork, width: if window.short { 216 } else { 480 }, height: if window.short { 216 } else { 480 }, fit: cover, corner: if window.short { 12 } else { 22 }, label: song.name)
                }
            }
        }
    }
}

#[component]
pub fn tv_lyric_current_text(app: enji::Client, line: LyricLine) -> impl View {
    ui! {
        if window.short {
            Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, style: title2, bold: true, lines: 2, lit: app.lyric_lit, lit_path: line.word_path, lit_clock: app.lyric_clock, lit_since: app.lyric_since, font_family: app.lyric_font)
        } else {
            Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, style: large_title, bold: true, lines: 2, lit: app.lyric_lit, lit_path: line.word_path, lit_clock: app.lyric_clock, lit_since: app.lyric_since, font_family: app.lyric_font)
        }
    }
}

/// Interactive scrollable TV lyrics: auto-follows the sung line and lets a
/// remote user scroll through every line and press Select to jump there.
#[component]
pub fn tv_lyrics_panel(
    app: enji::Client,
) -> impl View {
    ui! {
        if app.has_lyrics {
            ScrollView(scroll_to: app.scroll_to, scroll_key: app.scroll_tick, anchor: 0.35, indicators: hidden) {
                Column(gap: if window.short { 8 } else { 18 }, align: leading, padding_x: if window.short { 6 } else { 12 }, padding_y: if window.short { 20 } else { 28 }) {
                    ForEach(items: app.lyrics, key: key) |line| {
                        Button(id: tv_lyric_line, label: line.text, variant: lyric, width: fill) {
                            Column(gap: if window.short { 4 } else { 8 }, padding_x: if window.short { 8 } else { 14 }, padding_y: if window.short { 4 } else { 8 }, align: leading) {
                                if line.current {
                                    if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) {
                                        if window.short {
                                            Text(content: line.text, style: title2, bold: true, lines: 2, font_family: app.lyric_font)
                                        } else {
                                            Text(content: line.text, style: large_title, bold: true, lines: 2, font_family: app.lyric_font)
                                        }
                                    } else {
                                        tv_lyric_current_text(app: app, line: line)
                                    }
                                    if line.translated && app.show_translation && line.translation != "" {
                                        if window.short {
                                            Text(content: line.translation, style: callout, emphasis: secondary, lines: 2, font_family: app.lyric_font)
                                        } else {
                                            Text(content: line.translation, style: title3, emphasis: secondary, lines: 2, font_family: app.lyric_font)
                                        }
                                    }
                                } else {
                                    if app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram) {
                                        if window.short {
                                            Text(content: line.text, style: headline, emphasis: secondary, lines: 2, font_family: app.lyric_font)
                                        } else {
                                            Text(content: line.text, style: title2, emphasis: secondary, lines: 2, font_family: app.lyric_font)
                                        }
                                    } else {
                                        if window.short {
                                            Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, style: headline, emphasis: secondary, lines: 2, font_family: app.lyric_font)
                                        } else {
                                            Text(content: line.text, ruby: if app.show_furigana { line.ruby } else { "" }, style: title2, emphasis: secondary, lines: 2, font_family: app.lyric_font)
                                        }
                                    }
                                    if line.translated && app.show_translation && line.translation != "" {
                                        if window.short {
                                            Text(content: line.translation, style: caption, emphasis: tertiary, lines: 1, font_family: app.lyric_font)
                                        } else {
                                            Text(content: line.translation, style: callout, emphasis: tertiary, lines: 1, font_family: app.lyric_font)
                                        }
                                    }
                                }
                            }
                        } => app.seek_line(line.key)
                    }
                    Column(height: if window.short { 140 } else { 260 }) {
                        Spacer
                    }
                }
            }
        } else if app.buffering {
            Column(padding_y: if window.short { 48 } else { 96 }) {
                loading_lines()
            }
        } else {
            Column(padding_y: if window.short { 64 } else { 120 }, align: leading) {
                Text(content: tr! { "zh-Hans" => "暂无歌词", "en" => "No Lyrics" }, style: title2, emphasis: secondary)
            }
        }
    }
}

/// TV queue panel beside the cover: select any track with the remote to play.
#[component]
pub fn tv_queue_panel(app: enji::Client) -> impl View {
    ui! {
        Column(gap: if window.short { 10 } else { 18 }, padding_y: if window.short { 12 } else { 24 }) {
            Row(gap: 12, align: center) {
                if window.short {
                    Text(content: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, style: title3, bold: true)
                } else {
                    Text(content: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, style: title2, bold: true)
                }
                Spacer
                clear_play_next_button(app: app)
            }
            ScrollView(indicators: hidden) {
                Column(gap: if window.short { 4 } else { 8 }) {
                    ForEach(items: app.queue, key: index) |song| {
                        Button(id: tv_queued_song, label: song.name, variant: row, width: fill) {
                            queue_song_line(app: app, song: song)
                        } => app.play_queued(song.index)
                    }
                }
            }
            Watch(value: true) => app.ensure_queue_covers()
        }
    }
}

#[component]
pub fn tv_comments_panel(app: enji::Client) -> impl View {
    ui! {
        Column(gap: if window.short { 10 } else { 18 }, padding_y: if window.short { 12 } else { 24 }) {
            if window.short {
                Text(content: tr! { "zh-Hans" => "评论 {count}", "en" => "Comments {count}"; count: app.comments_total }, style: title3, bold: true)
            } else {
                Text(content: tr! { "zh-Hans" => "评论 {count}", "en" => "Comments {count}"; count: app.comments_total }, style: title2, bold: true)
            }
            ScrollView(indicators: hidden) {
                Column(gap: if window.short { 10 } else { 16 }) {
                    Column(gap: if window.short { 10 } else { 16 }, skeleton: app.comments_loading && app.comments_total == 0, skeleton_count: 5) {
                        ForEach(items: app.comments, key: id) |comment| {
                            comment_row(app: app, comment: comment)
                        }
                    }
                    if app.comments_loading && app.comments_total > 0 {
                        Progress(label: tr! { "zh-Hans" => "正在加载评论", "en" => "Loading comments" })
                    } else if app.comments_more {
                        Button(id: tv_more_comments, label: tr! { "zh-Hans" => "更多评论", "en" => "More Comments" }, shape: capsule) => app.more_comments()
                    }
                }
            }
            Watch(value: true) => app.show_panel(Panel::Comments)
        }
    }
}

#[component]
pub fn watch_play_ring(app: enji::Client) -> impl View {
    ui! {
        Stack(align: center) {
            Progress(style: ring, value: app.progress, total: 1, width: 54, stroke_width: 3, label: tr! { "zh-Hans" => "播放进度", "en" => "Progress" })
            Stack(nudge_key: app.cover_pulse_soft, nudge_scale: 1.04, nudge_motion: beat) {
                if app.playing {
                    IconButton(id: watch_pause, icon: "pause.fill", height: 44, font_size: 20, prominence: prominent, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                } else {
                    IconButton(id: watch_play, icon: "play.fill", height: 44, font_size: 20, prominence: prominent, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                }
            }
        }
    }
}

/// The playing song on a TV, as a music app stands there: the cover, what
/// plays, where it is and the controls down one side, and interactive lyrics,
/// queue or comments on the other. Android TV counts 960×540 dp
/// (`window.short`) where Apple TV counts 1920×1080 pt.
#[component]
pub fn tv_now_playing(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        if let Some(song) = app.current {
            Row(gap: if window.short { 32 } else { 88 }, padding_x: if window.short { 32 } else { 96 }, padding_y: if window.short { 12 } else { 24 }, align: center) {
                Watch(value: true) => app.ensure_lyrics()
                Column(gap: if window.short { 10 } else { 16 }, width: if window.short { 364 } else { 516 }, align: leading) {
                    tv_now_cover(app: app, song: song)
                    Column(gap: 2, align: leading) {
                        if window.short {
                            Text(content: song.name, style: title3, bold: true, lines: 1, font_family: app.track_font)
                            Text(content: song.artists, style: callout, emphasis: secondary, lines: 1, font_family: app.track_font)
                        } else {
                            Text(content: song.name, style: title2, bold: true, lines: 1, font_family: app.track_font)
                            Text(content: song.artists, style: headline, emphasis: secondary, lines: 1, font_family: app.track_font)
                        }
                        song_note(app: app)
                    }
                    tv_progress(app: app)
                    if window.short {
                        tv_small_controls(app: app)
                    } else {
                        tv_controls(app: app)
                    }
                    tv_now_secondary_actions(app: app, song: song)
                }
                Column(gap: 0) {
                    if !window.short {
                        Column(height: 112) { Spacer }
                    }
                    Row(gap: 0) { Spacer }
                    match draft.tv_panel {
                        TvNowPanel::Lyrics => { tv_lyrics_panel(app: app) }
                        TvNowPanel::Queue => { tv_queue_panel(app: app) }
                        TvNowPanel::Comments => { tv_comments_panel(app: app) }
                    }
                }
            }
        } else {
            Column(align: center, padding_y: if window.short { 160 } else { 240 }) {
                Text(content: tr! { "zh-Hans" => "还没有在播放的歌", "en" => "Nothing is playing" }, emphasis: secondary)
            }
        }
    }
}

/// TV preset sleep timer dialog without keyboard text input.
#[component]
pub fn tv_sleep_timer_dialog(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Modal(width: if window.short { 460 } else { 640 }) {
            Column(gap: 14, padding: 24) {
                Row(gap: 10, align: center) {
                    Text(content: tr! { "zh-Hans" => "定时关闭", "en" => "Sleep Timer" }, style: title3, bold: true)
                    Spacer
                    if app.sleep_timer_active {
                        Stack(variant: tint) {
                            if app.sleep_timer_end_of_track {
                                Text(content: tr! { "zh-Hans" => "播完当前歌曲", "en" => "End of Track" }, style: subheadline, bold: true)
                            } else {
                                Text(content: app.sleep_timer_countdown, style: headline, bold: true)
                            }
                        }
                    }
                }
                Column(gap: 6) {
                    Button(id: tv_timer_15, label: tr! { "zh-Hans" => "15 分钟", "en" => "15 Minutes" }, variant: row, width: fill, default_focus: true) => app.set_sleep_timer(15)
                    Button(id: tv_timer_30, label: tr! { "zh-Hans" => "30 分钟", "en" => "30 Minutes" }, variant: row, width: fill) => app.set_sleep_timer(30)
                    Button(id: tv_timer_45, label: tr! { "zh-Hans" => "45 分钟", "en" => "45 Minutes" }, variant: row, width: fill) => app.set_sleep_timer(45)
                    Button(id: tv_timer_60, label: tr! { "zh-Hans" => "60 分钟", "en" => "60 Minutes" }, variant: row, width: fill) => app.set_sleep_timer(60)
                    Button(id: tv_timer_eot, label: tr! { "zh-Hans" => "播完当前歌曲", "en" => "End of Track" }, variant: row, width: fill) => app.set_sleep_timer_end_of_track()
                    if app.sleep_timer_active {
                        Button(id: tv_timer_off, label: tr! { "zh-Hans" => "关闭定时", "en" => "Turn Off" }, role: destructive, width: fill) => app.clear_sleep_timer()
                    }
                }
                Row {
                    Spacer
                    Button(id: tv_timer_close, label: tr! { "zh-Hans" => "完成", "en" => "Done" }, shape: capsule) => draft.tv_sleep_timer_open.set(false)
                }
            }
            Shortcut(key: "escape") => draft.tv_sleep_timer_open.set(false)
        }
    }
}

/// Scannable LAN WebUI QR modal for phone-assisted search and control on TV.
#[component]
pub fn tv_web_ui_qr_dialog(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Modal(width: if window.short { 480 } else { 620 }) {
            Row(padding_x: if window.short { 24 } else { 40 }, padding_y: if window.short { 28 } else { 44 }) {
                Spacer
                Column(gap: if window.short { 16 } else { 24 }, align: center) {
                    if !app.web_ui_running {
                        Watch(value: true) => app.set_web_ui_enabled(true)
                    }
                    Text(content: tr! { "zh-Hans" => "手机扫码点歌", "en" => "Phone Control" }, style: title2, bold: true)
                    if app.web_ui_error != "" {
                        Text(content: app.web_ui_error, style: callout, color: status.error, lines: 2)
                    } else if app.web_ui_running && app.web_ui_qr.url != "" {
                        Stack(variant: qr, appearance: light) {
                            Column(padding: if window.short { 14 } else { 20 }) {
                                Image(source: app.web_ui_qr, width: if window.short { 180 } else { 280 }, height: if window.short { 180 } else { 280 }, label: tr! { "zh-Hans" => "网页控制二维码", "en" => "WebUI QR Code" })
                            }
                        }
                        if app.web_ui_lan_url != "" {
                            Text(content: app.web_ui_lan_url, style: callout, emphasis: secondary, lines: 1)
                        } else if app.web_ui_local_url != "" {
                            Text(content: app.web_ui_local_url, style: callout, emphasis: secondary, lines: 1)
                        }
                    } else {
                        Column(padding_y: 48, align: center) {
                            Progress(label: tr! { "zh-Hans" => "正在启动网页控制", "en" => "Starting WebUI" })
                        }
                    }
                    Button(id: tv_web_ui_qr_close, label: tr! { "zh-Hans" => "完成", "en" => "Done" }, prominence: prominent, shape: capsule, height: if window.short { 44 } else { 62 }, default_focus: true) => draft.tv_web_ui_qr_open.set(false)
                }
                Spacer
            }
            Shortcut(key: "escape") => draft.tv_web_ui_qr_open.set(false)
        }
    }
}

/// The playing song on a watch: full-bleed blurred cover, song title and
/// artists, circular progress around play/pause, and compact actions for
/// lyrics, queue and playback mode.
#[component]
pub fn watch_now_playing(
    app: enji::Client,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Stack(appearance: dark) {
            if let Some(song) = app.current {
                if app.panel_open {
                    Column(gap: 2, padding_x: 6) {
                        Column(variant: watch_top_room) {}
                        Row(gap: 6, padding_x: 8, align: center) {
                            Text(content: song.name, style: caption, bold: true, lines: 1, font_family: app.track_font)
                            Spacer
                            IconButton(id: watch_close_panel, icon: "chevron.down", height: 28, font_size: 14, label: tr! { "zh-Hans" => "收起", "en" => "Close" }) => app.toggle_panel(app.panel)
                        }
                        match app.panel {
                            Panel::Lyrics => { lyrics(app: app) }
                            Panel::Comments => { comments_panel(app: app) }
                            Panel::Details => { details_panel(app: app) }
                        }
                    }
                } else {
                    Column(gap: 4, padding_x: 10, align: center) {
                        Column(variant: watch_top_room) {}
                        Row(gap: 2, align: center) {
                            Column(gap: 1, padding_x: if app.has_player_actions { 2 } else { 8 }, align: center) {
                                Text(content: song.name, style: headline, bold: true, lines: 1, font_family: app.track_font)
                                Text(content: song.artists, style: caption, emphasis: secondary, lines: 1, font_family: app.track_font)
                            }
                            player_plugin_button(app: app, song: song)
                        }
                        Spacer
                        Row(gap: 6, align: center) {
                            IconButton(id: watch_previous, icon: "backward.fill", height: 36, font_size: 16, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
                            watch_play_ring(app: app)
                            IconButton(id: watch_next, icon: "forward.fill", height: 36, font_size: 16, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
                        }
                        Spacer
                        Row(gap: if app.fm { 2 } else { 6 }, padding_y: 2, align: center) {
                            fm_dislike_button(app: app)
                            like_button(app: app)
                            IconButton(id: watch_lyrics, icon: "quote.bubble", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }) => app.toggle_panel(Panel::Lyrics)
                            PopoverButton(id: watch_queue, presented: draft.now_queue_open, label: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, icon: "music.note.list", font_size: 15, prominence: plain) {
                                watch_queue_list(app: app)
                            }
                            mode_button(app: app)
                        }
                    }
                }
                Watch(value: true) => app.ensure_lyrics()
                Watch(value: app.scroll_tick) => draft.line.set(app.scroll_to)
                Watch(value: app.current_id) => draft.browsing.set(false)
            } else {
                Column(align: center, padding_x: 20) {
                    Spacer
                    Text(content: tr! { "zh-Hans" => "还没有在播放的歌", "en" => "Nothing is playing" }, style: callout, emphasis: secondary)
                    Spacer
                }
            }
        }
    }
}

/// The queue in a watch popover dialog: each song as a single-column row.
#[component]
pub fn watch_queue_list(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 6) {
            Text(content: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, style: headline)
            clear_play_next_button(app: app)
            ForEach(items: app.queue, key: index) |song| {
                queue_song_row(app: app, song: song)
            }
        }
    }
}

/// NetEase's annual report uses a mobile browsing environment. A native
/// close button stays reachable even when the remote page cannot load.
#[component]
pub fn report_dialog(app: enji::Client) -> impl View {
    ui! {
        Modal(width: 430, height: 720) {
            Column(gap: 0) {
                Row(padding: 8) {
                    Spacer
                    IconButton(id: close_report, icon: "xmark", prominence: plain, label: tr! { "zh-Hans" => "关闭", "en" => "Close" }) => app.close_report()
                }
                WebPage(url: app.report_url, cookies_file: app.cookie_file, cookie_domain: app.cookie_domain, user_agent: app.report_agent, content_mode: mobile, close_on: app.report_close, init_script: app.report_init_script, label: tr! { "zh-Hans" => "年度听歌报告", "en" => "Annual Report" }) => app.close_report()
            }
            Shortcut(key: "escape") => app.close_report()
        }
    }
}

/// Listening together, in the accent while in a room.
#[component]
pub fn together_button(app: enji::Client) -> impl View {
    ui! {
        if app.together && app.login == Login::In {
            if app.together_room != "" {
                Stack(variant: tint) {
                    IconButton(id: in_together, icon: "headphones", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "一起听中", "en" => "Listening Together" }) => app.open_together()
                }
            } else {
                IconButton(id: open_together, icon: "headphones", height: if app.android { 48 } else if app.windows { 36 } else { 32 }, font_size: 16, prominence: plain, label: tr! { "zh-Hans" => "一起听", "en" => "Listen Together" }) => app.open_together()
            }
        }
    }
}

/// Starting a room or joining one, and who is in it.
#[component]
pub fn together_dialog(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_together_dialog(app: app)
        } else {
            together_sheet(app: app)
        }
    }
}

#[component]
pub fn together_sheet(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Modal(width: if window.tv { 860 } else { 420 }) {
            Column(gap: 16, padding: 22) {
                Text(content: tr! { "zh-Hans" => "一起听", "en" => "Listen Together" }, style: title3, bold: true)
                if app.together_room != "" {
                    Row(gap: 12, align: center) {
                        ForEach(items: app.together_users, key: id) |user| {
                            Column(gap: 6, align: center) {
                                Image(source: user.avatar, width: 52, height: 52, fit: cover, corner: 26, label: user.name)
                                Text(content: user.name, style: caption, lines: 1)
                            }
                        }
                    }
                    if app.together_struggling {
                        Text(content: tr! { "zh-Hans" => "连接中断，正在重试", "en" => "Reconnecting" }, style: callout, emphasis: secondary)
                    } else if app.together_alone {
                        Text(content: tr! { "zh-Hans" => "把邀请链接发给对方，在网易云音乐里打开就能加入", "en" => "Send the link: it opens in NetEase Cloud Music" }, style: callout, emphasis: secondary)
                    }
                    Row(gap: 10) {
                        if !window.tv {
                            Button(id: copy_together_link, label: tr! { "zh-Hans" => "复制邀请链接", "en" => "Copy Invite Link" }, icon: "link") => app.copy_together_link()
                        }
                        Spacer
                        Button(id: leave_together, label: tr! { "zh-Hans" => "退出", "en" => "Leave" }, role: destructive) => app.leave_together()
                    }
                } else {
                    if window.tv {
                        Button(id: tv_create_together, label: tr! { "zh-Hans" => "创建房间", "en" => "Start a Room" }, prominence: prominent, enabled: !app.together_busy, default_focus: true) => app.create_together()
                    } else {
                        Button(id: create_together, label: tr! { "zh-Hans" => "创建房间", "en" => "Start a Room" }, prominence: prominent, enabled: !app.together_busy) => app.create_together()
                        Row(gap: 10, align: center) {
                            TextInput(id: together_link, label: tr! { "zh-Hans" => "邀请链接", "en" => "Invite Link" }, label_hidden: true, value: draft.together_link, prompt: tr! { "zh-Hans" => "粘贴邀请链接", "en" => "Paste an invite link" })
                            Button(id: join_together, label: tr! { "zh-Hans" => "加入", "en" => "Join" }, enabled: draft.together_link != "" && !app.together_busy, clears: draft.together_link) => app.join_together(draft.together_link)
                        }
                    }
                }
                Row(gap: 10) {
                    Spacer
                    Button(id: close_together, label: tr! { "zh-Hans" => "完成", "en" => "Done" }) => app.close_together()
                }
            }
            Shortcut(key: "escape") => app.close_together()
        }
    }
}

#[component]
pub fn watch_together_dialog(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 10, variant: watch_modal) {
                    Text(content: tr! { "zh-Hans" => "一起听", "en" => "Listen Together" }, style: headline, bold: true)
                    if app.together_room != "" {
                        ForEach(items: app.together_users, key: id) |user| {
                            Row(gap: 8, align: center) {
                                Image(source: user.avatar, width: 32, height: 32, fit: cover, corner: 16, label: user.name)
                                Text(content: user.name, style: callout, lines: 1)
                            }
                        }
                        if app.together_struggling {
                            Text(content: tr! { "zh-Hans" => "连接中断，正在重试", "en" => "Reconnecting" }, style: caption, emphasis: secondary)
                        }
                        Button(id: leave_together, label: tr! { "zh-Hans" => "退出", "en" => "Leave" }, role: destructive, width: fill) => app.leave_together()
                    } else {
                        Button(id: create_together, label: tr! { "zh-Hans" => "创建房间", "en" => "Start a Room" }, prominence: prominent, width: fill, enabled: !app.together_busy) => app.create_together()
                        TextInput(id: together_link, label: tr! { "zh-Hans" => "邀请链接", "en" => "Invite Link" }, label_hidden: true, value: draft.together_link, prompt: tr! { "zh-Hans" => "粘贴邀请链接", "en" => "Paste an invite link" })
                        Button(id: join_together, label: tr! { "zh-Hans" => "加入", "en" => "Join" }, width: fill, enabled: draft.together_link != "" && !app.together_busy, clears: draft.together_link) => app.join_together(draft.together_link)
                    }
                    Button(id: close_together, label: tr! { "zh-Hans" => "完成", "en" => "Done" }, width: fill) => app.close_together()
                }
            }
            Shortcut(key: "escape") => app.close_together()
        }
    }
}

/// The songs played in turn, the playing one bold; a press plays one.
#[component]
pub fn queue_list(
    app: enji::Client,
    width: f64,
    active: bool,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        Column(gap: 8, padding: 12, width: width, height: 480) {
            Row(gap: 8, align: center) {
                Text(content: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, style: headline)
                Spacer
                clear_play_next_button(app: app)
                if !window.tv && !window.watch && !draft.queue_filter_open {
                    IconButton(id: open_queue_filter, icon: "magnifyingglass", font_size: 14, height: 28, prominence: plain, label: tr! { "zh-Hans" => "筛选队列", "en" => "Filter Queue" }) => draft.queue_filter_open.set(true)
                }
            }
            if !window.tv && !window.watch && draft.queue_filter_open {
                Row(gap: 6, align: center) {
                    Search(id: queue_filter_input, value: draft.queue_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 32, font_size: 13, auto_focus: true)
                    IconButton(id: close_queue_filter, icon: "xmark", font_size: 13, height: 28, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.queue_filter_open.set(false)
                }
            }
            if draft.queue_filter == "" {
                ScrollView {
                    Column(gap: 2) {
                        ForEach(items: app.queue, key: index) |song| {
                            queue_song_row(app: app, song: song)
                        }
                    }
                }
            } else {
                Query(id: queue_filter_query, query: app.filter_queue(draft.queue_filter)) |res| {
                    Column(gap: 6) {
                        Row(padding_x: 4, align: center) {
                            Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                            Spacer
                        }
                        if res.matched > 0 {
                            ScrollView {
                                Column(gap: 2) {
                                    ForEach(items: res.songs, key: index) |song| {
                                        queue_song_row(app: app, song: song)
                                    }
                                }
                            }
                        } else {
                            Spacer
                            Column(gap: 8, align: center) {
                                Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                Button(id: clear_queue_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 30) => draft.queue_filter.set("")
                            }
                            Spacer
                        }
                    }
                }
            }
            if !window.tv && !window.watch {
                Shortcut(key: "cmd+f", enabled: active) => draft.queue_filter_open.set(true)
                Shortcut(key: "escape", enabled: active && draft.queue_filter_open) => draft.queue_filter_open.set(false)
            }
            if !draft.queue_filter_open {
                Watch(value: true) => draft.queue_filter.set("")
            }
        }
    }
}

#[component]
pub fn clear_play_next_button(app: enji::Client) -> impl View {
    ui! {
        if app.play_next_count > 0 {
            Button(id: clear_play_next, label: tr! { "zh-Hans" => "清除插队（{n}）", "en" => "Clear Play Next ({n})"; n: app.play_next_count }, prominence: plain) => app.clear_play_next()
        }
    }
}

#[component]
pub fn queue_song_row(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        if window.watch {
            if app.has_track_actions {
                Button(id: watch_queued_with_plugins, label: song.name, variant: row, width: fill) {
                    queue_song_line(app: app, song: song)
                    ContextMenu {
                        MenuItem(id: watch_queued_add_p, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(Source::Queue, song.index)
                        MenuItem(id: watch_queued_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                    }
                } => app.play_queued(song.index)
            } else {
                Button(id: watch_queued, label: song.name, variant: row, width: fill) {
                    queue_song_line(app: app, song: song)
                    ContextMenu {
                        MenuItem(id: watch_queued_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(Source::Queue, song.index)
                    }
                } => app.play_queued(song.index)
            }
        } else if app.has_track_actions {
            Button(id: queued_with_plugins, label: song.name, variant: row) {
                queue_song_line(app: app, song: song)
                ContextMenu {
                    MenuItem(id: queued_add_p, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(Source::Queue, song.index)
                    MenuItem(id: queued_copy_name_p, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: queued_copy_artist_p, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    MenuItem(id: queued_plugins, label: tr! { "zh-Hans" => "插件操作…", "en" => "Plugin Actions…" }, icon: "puzzlepiece.extension") => app.open_plugin_actions(song, false)
                    Divider
                    MenuItem(id: queued_remove, label: tr! { "zh-Hans" => "从播放队列中删除", "en" => "Remove from Queue" }, icon: "trash", role: destructive, enabled: song.index != app.queue_at) => app.remove_from_queue(song.index)
                }
            } => app.play_queued(song.index)
        } else {
            Button(id: queued, label: song.name, variant: row) {
                queue_song_line(app: app, song: song)
                ContextMenu {
                    MenuItem(id: queued_add, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(Source::Queue, song.index)
                    MenuItem(id: queued_copy_name, label: tr! { "zh-Hans" => "复制歌曲名", "en" => "Copy Song Name" }, icon: "square.on.square", enabled: song.name != "") => app.copy_text(CopyKind::SongName, song.name)
                    MenuItem(id: queued_copy_artist, label: tr! { "zh-Hans" => "复制歌手名", "en" => "Copy Artist Name" }, icon: "square.on.square", enabled: song.artists != "") => app.copy_text(CopyKind::ArtistName, song.artists)
                    Divider
                    MenuItem(id: unqueue, label: tr! { "zh-Hans" => "从播放队列中删除", "en" => "Remove from Queue" }, icon: "trash", role: destructive, enabled: song.index != app.queue_at) => app.remove_from_queue(song.index)
                }
            } => app.play_queued(song.index)
        }
    }
}

#[component]
pub fn queue_song_line(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        Row(gap: if window.watch { 8 } else { 10 }, padding_x: 8, padding_y: 6, align: center) {
            if window.watch {
                Image(source: song.cover, width: 30, height: 30, fit: cover, corner: 6)
            } else {
                Stack(width: 40, height: 40) {
                    cover_placeholder(side: 40.0)
                    Image(source: song.cover, width: 40, height: 40, fit: cover, corner: 6)
                }
            }
            Column(gap: if window.watch { 1 } else { 2 }, align: leading) {
                if song.index == app.queue_at && window.watch {
                    Text(content: song.name, lines: 1, bold: true, color: accent, font_family: app.track_font)
                } else {
                    Text(content: song.name, lines: 1, bold: song.index == app.queue_at, font_family: app.track_font)
                }
                Row(gap: 4, align: center) {
                    if song.vip && !song.unavailable && !song.downloaded && song.file == "" && !window.watch {
                        vip_badge(member: app.member)
                    }
                    Text(content: song.artists, style: caption, emphasis: secondary, lines: 1, font_family: app.track_font)
                }
            }
            Spacer
            if !window.watch {
                Text(content: song.duration, style: caption, emphasis: tertiary, lines: 1)
            }
        }
    }
}

/// Local and NetEase playlists to add a song to.
#[component]
pub fn playlist_chooser(
    app: enji::Client,
    song: enji::Song,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        if window.watch {
            watch_playlist_chooser(app: app, song: song)
        } else {
            Modal(width: 380) {
                Column(gap: 14, padding: 22) {
                    Row(gap: 8, align: center) {
                        Column(gap: 4, align: leading) {
                            Text(content: tr! { "zh-Hans" => "添加到歌单", "en" => "Add to Playlist" }, style: title3, bold: true)
                            Text(content: song.name, style: subheadline, emphasis: secondary, lines: 1)
                        }
                        Spacer
                        if !window.tv && !draft.chooser_filter_open {
                            IconButton(id: open_chooser_filter, icon: "magnifyingglass", font_size: 15, height: 30, prominence: plain, label: tr! { "zh-Hans" => "筛选歌单", "en" => "Filter Playlists" }) => draft.chooser_filter_open.set(true)
                        }
                    }
                    if !window.tv && draft.chooser_filter_open {
                        Row(gap: 6, align: center) {
                            Search(id: chooser_filter_input, value: draft.chooser_filter, prompt: tr! { "zh-Hans" => "筛选歌单", "en" => "Filter playlists" }, height: 34, font_size: 13, auto_focus: true)
                            IconButton(id: close_chooser_filter, icon: "xmark", font_size: 14, height: 28, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.chooser_filter_open.set(false)
                        }
                    }
                    Column(height: 340) {
                        if draft.chooser_filter == "" {
                            ScrollView {
                                Column(gap: 4) {
                                    Button(id: chooser_new_local, label: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }, variant: row) {
                                        Row(gap: 12, padding_x: 8, padding_y: 6, align: center) {
                                            Stack(variant: placeholder, width: 44, height: 44) {
                                                Stack(variant: tint) {
                                                    Label(title: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }, icon: "plus", display: icon, font_size: 18)
                                                }
                                            }
                                            Text(content: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }, bold: true, lines: 1)
                                            Spacer
                                        }
                                    } => app.begin_naming_local()
                                    Column(padding_x: 8, padding_y: 4) {
                                        Text(content: tr! { "zh-Hans" => "本地歌单", "en" => "Local Playlists" }, style: caption, emphasis: secondary)
                                    }
                                    if let Some(liked) = app.local_liked_list {
                                        Button(id: choose_local_liked, label: liked.name, variant: row) {
                                            Row(gap: 12, padding_x: 8, padding_y: 6, align: center) {
                                                if liked.cover.url != "" {
                                                    Image(source: liked.cover, width: 44, height: 44, fit: cover, corner: 6)
                                                } else {
                                                    Image(source: "assets/cover-place.png", width: 44, height: 44, fit: cover, corner: 6)
                                                }
                                                Column(gap: 2, align: leading) {
                                                    Text(content: liked.name, lines: 1)
                                                    Text(content: liked.detail, style: caption, emphasis: secondary, lines: 1)
                                                }
                                                Spacer
                                            }
                                        } => app.add_to_playlist(liked.id)
                                    }
                                    ForEach(items: app.local_playlists, key: id) |list| {
                                        Button(id: choose_local_list, label: list.name, variant: row) {
                                            Row(gap: 12, padding_x: 8, padding_y: 6, align: center) {
                                                if list.cover.url != "" {
                                                    Image(source: list.cover, width: 44, height: 44, fit: cover, corner: 6)
                                                } else {
                                                    Image(source: "assets/cover-place.png", width: 44, height: 44, fit: cover, corner: 6)
                                                }
                                                Column(gap: 2, align: leading) {
                                                    Text(content: list.name, lines: 1)
                                                    Text(content: list.detail, style: caption, emphasis: secondary, lines: 1)
                                                }
                                                Spacer
                                            }
                                        } => app.add_to_playlist(list.id)
                                    }
                                    if app.netease && app.login == Login::In {
                                        Column(padding_x: 8, padding_y: 6) {
                                            if song.id > 0 {
                                                Text(content: tr! { "zh-Hans" => "网易云歌单", "en" => "NetEase Playlists" }, style: caption, emphasis: secondary)
                                            } else {
                                                Text(content: tr! { "zh-Hans" => "网易云歌单 · 需先匹配", "en" => "NetEase Playlists · Match First" }, style: caption, emphasis: secondary)
                                            }
                                        }
                                        ForEach(items: app.mine, key: id) |list| {
                                            if list.owned {
                                                Button(id: choose_list, label: list.name, variant: row, enabled: song.id > 0) {
                                                    Stack(opacity: if song.id > 0 { 1.0 } else { 0.45 }) {
                                                        Row(gap: 12, padding_x: 8, padding_y: 6, align: center) {
                                                            if list.cover.url != "" {
                                                                Image(source: list.cover, width: 44, height: 44, fit: cover, corner: 6)
                                                            } else {
                                                                Image(source: "assets/cover-place.png", width: 44, height: 44, fit: cover, corner: 6)
                                                            }
                                                            Column(gap: 2, align: leading) {
                                                                Text(content: list.name, lines: 1)
                                                                Text(content: list.detail, style: caption, emphasis: secondary, lines: 1)
                                                            }
                                                            Spacer
                                                        }
                                                    }
                                                } => app.add_to_playlist(list.id)
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            Query(id: chooser_filter_query, query: app.filter_playlist_chooser(draft.chooser_filter)) |res| {
                                Column(gap: 4) {
                                    Row(padding_x: 8, padding_y: 2, align: center) {
                                        Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                        Spacer
                                    }
                                    if res.matched > 0 {
                                        ScrollView {
                                            Column(gap: 4) {
                                                if let Some(liked) = res.local_liked_list {
                                                    chooser_playlist_row(app: app, list: liked, enabled: true)
                                                }
                                                ForEach(items: res.local_playlists, key: id) |list| {
                                                    chooser_playlist_row(app: app, list: list, enabled: true)
                                                }
                                                if app.netease && app.login == Login::In {
                                                    ForEach(items: res.owned_cloud, key: id) |list| {
                                                        chooser_playlist_row(app: app, list: list, enabled: song.id > 0)
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        Spacer
                                        Column(gap: 8, align: center) {
                                            Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                            Button(id: clear_chooser_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 30) => draft.chooser_filter.set("")
                                        }
                                        Spacer
                                    }
                                }
                            }
                        }
                    }
                    Row {
                        Spacer
                        Button(id: cancel_choosing, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }) => app.cancel_choosing()
                    }
                }
                if !window.tv {
                    Shortcut(key: "cmd+f") => draft.chooser_filter_open.set(true)
                    Shortcut(key: "escape", enabled: draft.chooser_filter_open) => draft.chooser_filter_open.set(false)
                }
                Shortcut(key: "escape", enabled: !draft.chooser_filter_open) => app.cancel_choosing()
                Watch(value: song.id) => draft.chooser_filter_open.set(false)
                Watch(value: song.id) => draft.chooser_filter.set("")
                Watch(value: song.name) => draft.chooser_filter_open.set(false)
                Watch(value: song.name) => draft.chooser_filter.set("")
                if !draft.chooser_filter_open {
                    Watch(value: true) => draft.chooser_filter.set("")
                }
            }
        }
    }
}

#[component]
pub fn chooser_playlist_row(app: enji::Client, list: enji::Playlist, enabled: bool) -> impl View {
    ui! {
        Button(id: choose_filtered_list, label: list.name, variant: row, enabled: enabled) {
            Stack(opacity: if enabled { 1.0 } else { 0.45 }) {
                Row(gap: 12, padding_x: 8, padding_y: 6, align: center) {
                    if list.cover.url != "" {
                        Image(source: list.cover, width: 44, height: 44, fit: cover, corner: 6)
                    } else {
                        Image(source: "assets/cover-place.png", width: 44, height: 44, fit: cover, corner: 6)
                    }
                    Column(gap: 2, align: leading) {
                        Text(content: list.name, lines: 1)
                        Text(content: list.detail, style: caption, emphasis: secondary, lines: 1)
                    }
                    Spacer
                }
            }
        } => app.add_to_playlist(list.id)
    }
}

#[component]
pub fn watch_playlist_chooser(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 8, variant: watch_modal) {
                    Text(content: tr! { "zh-Hans" => "添加到歌单", "en" => "Add to Playlist" }, style: headline, bold: true)
                    Button(id: watch_chooser_new_local, label: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }, icon: "plus", width: fill) => app.begin_naming_local()
                    if let Some(liked) = app.local_liked_list {
                        Button(id: watch_choose_local_liked, label: liked.name, variant: row, width: fill) {
                            Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                                if liked.cover.url != "" {
                                    Image(source: liked.cover, width: 32, height: 32, fit: cover, corner: 6)
                                } else {
                                    Image(source: "assets/cover-place.png", width: 32, height: 32, fit: cover, corner: 6)
                                }
                                Text(content: liked.name, lines: 1)
                                Spacer
                            }
                        } => app.add_to_playlist(liked.id)
                    }
                    ForEach(items: app.local_playlists, key: id) |list| {
                        Button(id: watch_choose_local_list, label: list.name, variant: row, width: fill) {
                            Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                                if list.cover.url != "" {
                                    Image(source: list.cover, width: 32, height: 32, fit: cover, corner: 6)
                                } else {
                                    Image(source: "assets/cover-place.png", width: 32, height: 32, fit: cover, corner: 6)
                                }
                                Text(content: list.name, lines: 1)
                                Spacer
                            }
                        } => app.add_to_playlist(list.id)
                    }
                    if app.netease && app.login == Login::In && song.id > 0 {
                        ForEach(items: app.mine, key: id) |list| {
                            if list.owned {
                                Button(id: choose_list, label: list.name, variant: row, width: fill) {
                                    Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                                        if list.cover.url != "" {
                                            Image(source: list.cover, width: 32, height: 32, fit: cover, corner: 6)
                                        } else {
                                            Image(source: "assets/cover-place.png", width: 32, height: 32, fit: cover, corner: 6)
                                        }
                                        Text(content: list.name, lines: 1)
                                        Spacer
                                    }
                                } => app.add_to_playlist(list.id)
                            }
                        }
                    }
                    Button(id: cancel_choosing, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, width: fill) => app.cancel_choosing()
                }
            }
            Shortcut(key: "escape") => app.cancel_choosing()
        }
    }
}

/// A new playlist's name.
/// The NetEase song a local file is, chosen from a search for its name.
#[component]
pub fn match_dialog(app: enji::Client, song: enji::Song, #[session] draft: MainDraft) -> impl View {
    ui! {
        Modal(width: 460) {
            Column(gap: 14, padding: 22) {
                Column(gap: 4, align: leading) {
                    Text(content: tr! { "zh-Hans" => "匹配网易云歌曲", "en" => "Match on NetEase" }, style: title3, bold: true)
                    Text(content: tr! { "zh-Hans" => "{name} · {artists} · {time}", "en" => "{name} · {artists} · {time}"; name: song.name, artists: song.artists, time: song.duration }, style: subheadline, emphasis: secondary, lines: 1)
                }
                Search(id: match_search, value: draft.match_words, prompt: tr! { "zh-Hans" => "歌名、歌手", "en" => "Title, singer" }) => app.search_matching(draft.match_words)
                Column(height: 360) {
                    if !app.match_loading && !app.has_match_candidates {
                        Column(padding_y: 60, align: center) {
                            Text(content: tr! { "zh-Hans" => "没有找到", "en" => "Nothing found" }, emphasis: secondary)
                        }
                    } else {
                        ScrollView {
                            Column(gap: 2, skeleton: app.match_loading) {
                                ForEach(items: app.match_candidates, key: id) |found| {
                                    Button(id: choose_match, label: found.name, variant: row, clears: draft.match_words) {
                                        Row(gap: 12, padding_x: 8, padding_y: 6, align: center) {
                                            Image(source: found.cover, width: 44, height: 44, fit: cover, corner: 6)
                                            Column(gap: 2, align: leading) {
                                                Text(content: found.name, lines: 1)
                                                if found.album != "" {
                                                    Text(content: tr! { "zh-Hans" => "{artists} · {album}", "en" => "{artists} · {album}"; artists: found.artists, album: found.album }, style: caption, emphasis: secondary, lines: 1)
                                                } else {
                                                    Text(content: found.artists, style: caption, emphasis: secondary, lines: 1)
                                                }
                                            }
                                            Spacer
                                            if found.id == song.id {
                                                Stack(variant: tint) {
                                                    Label(title: tr! { "zh-Hans" => "当前匹配", "en" => "Current match" }, icon: "checkmark", display: icon, font_size: 14)
                                                }
                                            }
                                            Text(content: found.duration, style: caption, emphasis: tertiary, lines: 1)
                                        }
                                    } => app.choose_match(found.id)
                                }
                            }
                        }
                    }
                }
                Row(gap: 10) {
                    Button(id: unmatch, label: tr! { "zh-Hans" => "都不是", "en" => "None of These" }, clears: draft.match_words) => app.unmatch()
                    Spacer
                    Button(id: cancel_matching, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, clears: draft.match_words) => app.cancel_matching()
                }
            }
            Shortcut(key: "escape") => app.cancel_matching()
        }
    }
}

#[component]
pub fn naming_dialog(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        if window.watch {
            watch_naming_dialog(app: app)
        } else {
            Modal(width: 360) {
                Column(gap: 16, padding: 22) {
                    if app.naming_local {
                        Text(content: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }, style: title3, bold: true)
                    } else {
                        Text(content: tr! { "zh-Hans" => "新建歌单", "en" => "New Playlist" }, style: title3, bold: true)
                    }
                    if let Some(pending) = app.adding {
                        Text(content: pending.name, style: subheadline, emphasis: secondary, lines: 1)
                    } else {
                        if app.netease && app.login == Login::In {
                            Row(gap: 8, align: center) {
                                if !app.naming_local {
                                    Button(id: naming_kind_netease_on, label: tr! { "zh-Hans" => "网易云歌单", "en" => "NetEase" }, prominence: prominent, shape: capsule, height: 30) => app.set_naming_local(false)
                                    Button(id: naming_kind_local_off, label: tr! { "zh-Hans" => "本地歌单", "en" => "Local" }, shape: capsule, height: 30) => app.set_naming_local(true)
                                } else {
                                    Button(id: naming_kind_netease_off, label: tr! { "zh-Hans" => "网易云歌单", "en" => "NetEase" }, shape: capsule, height: 30) => app.set_naming_local(false)
                                    Button(id: naming_kind_local_on, label: tr! { "zh-Hans" => "本地歌单", "en" => "Local" }, prominence: prominent, shape: capsule, height: 30) => app.set_naming_local(true)
                                }
                                Spacer
                            }
                        }
                    }
                    TextInput(id: new_name, label: tr! { "zh-Hans" => "歌单名称", "en" => "Name" }, label_hidden: true, value: draft.new_name, prompt: tr! { "zh-Hans" => "歌单名称", "en" => "Name" }, submit: clear) => app.create_playlist(draft.new_name)
                    Row(gap: 10) {
                        Spacer
                        Button(id: cancel_naming, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }) => app.cancel_naming()
                        Button(id: create_playlist, label: tr! { "zh-Hans" => "新建", "en" => "Create" }, prominence: prominent, enabled: draft.new_name != "", clears: draft.new_name) => app.create_playlist(draft.new_name)
                    }
                }
                Shortcut(key: "escape") => app.cancel_naming()
            }
        }
    }
}

#[component]
pub fn watch_naming_dialog(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 10, variant: watch_modal) {
                    if app.naming_local {
                        Text(content: tr! { "zh-Hans" => "新建本地歌单", "en" => "New Local Playlist" }, style: headline, bold: true)
                    } else {
                        Text(content: tr! { "zh-Hans" => "新建歌单", "en" => "New Playlist" }, style: headline, bold: true)
                    }
                    if let Some(pending) = app.adding {
                        Text(content: pending.name, style: caption, emphasis: secondary, lines: 1)
                    } else {
                        if app.netease && app.login == Login::In {
                            if !app.naming_local {
                                Button(id: watch_naming_to_local, label: tr! { "zh-Hans" => "切换为本地歌单", "en" => "Switch to Local" }, width: fill) => app.set_naming_local(true)
                            } else {
                                Button(id: watch_naming_to_netease, label: tr! { "zh-Hans" => "切换为网易云歌单", "en" => "Switch to NetEase" }, width: fill) => app.set_naming_local(false)
                            }
                        }
                    }
                    TextInput(id: new_name, label: tr! { "zh-Hans" => "歌单名称", "en" => "Name" }, label_hidden: true, value: draft.new_name, prompt: tr! { "zh-Hans" => "歌单名称", "en" => "Name" }, submit: clear) => app.create_playlist(draft.new_name)
                    Button(id: create_playlist, label: tr! { "zh-Hans" => "新建", "en" => "Create" }, prominence: prominent, width: fill, enabled: draft.new_name != "", clears: draft.new_name) => app.create_playlist(draft.new_name)
                    Button(id: cancel_naming, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, width: fill) => app.cancel_naming()
                }
            }
            Shortcut(key: "escape") => app.cancel_naming()
        }
    }
}

#[component]
pub fn profile_edit_dialog(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Modal(width: 420) {
            Column(gap: 16, padding: 22) {
                Text(content: tr! { "zh-Hans" => "编辑资料", "en" => "Edit Profile" }, style: title3, bold: true)
                Column(gap: 6, align: leading) {
                    Text(content: tr! { "zh-Hans" => "昵称", "en" => "Nickname" }, style: caption, emphasis: secondary)
                    TextInput(id: edit_profile_nickname, label: tr! { "zh-Hans" => "昵称", "en" => "Nickname" }, label_hidden: true, value: draft.edit_nickname, prompt: tr! { "zh-Hans" => "昵称", "en" => "Nickname" })
                }
                Column(gap: 6, align: leading) {
                    Text(content: tr! { "zh-Hans" => "简介", "en" => "Bio" }, style: caption, emphasis: secondary)
                    TextInput(id: edit_profile_signature, label: tr! { "zh-Hans" => "简介", "en" => "Bio" }, label_hidden: true, value: draft.edit_signature, prompt: tr! { "zh-Hans" => "简介", "en" => "Bio" }, kind: multiline)
                }
                Column(gap: 6, align: leading) {
                    Text(content: tr! { "zh-Hans" => "性别", "en" => "Gender" }, style: caption, emphasis: secondary)
                    Row(gap: 8, align: center) {
                        if draft.edit_gender == 0 {
                            Button(id: gender_secret_on, label: tr! { "zh-Hans" => "保密", "en" => "Private" }, shape: capsule, prominence: prominent) => draft.edit_gender.set(0)
                        } else {
                            Button(id: gender_secret, label: tr! { "zh-Hans" => "保密", "en" => "Private" }, shape: capsule) => draft.edit_gender.set(0)
                        }
                        if draft.edit_gender == 1 {
                            Button(id: gender_male_on, label: tr! { "zh-Hans" => "男", "en" => "Male" }, shape: capsule, prominence: prominent) => draft.edit_gender.set(1)
                        } else {
                            Button(id: gender_male, label: tr! { "zh-Hans" => "男", "en" => "Male" }, shape: capsule) => draft.edit_gender.set(1)
                        }
                        if draft.edit_gender == 2 {
                            Button(id: gender_female_on, label: tr! { "zh-Hans" => "女", "en" => "Female" }, shape: capsule, prominence: prominent) => draft.edit_gender.set(2)
                        } else {
                            Button(id: gender_female, label: tr! { "zh-Hans" => "女", "en" => "Female" }, shape: capsule) => draft.edit_gender.set(2)
                        }
                    }
                }
                if app.account_busy {
                    Row(gap: 8, align: center) {
                        Progress
                        if app.account_notice != "" {
                            Text(content: app.account_notice, style: caption, emphasis: secondary, lines: 1)
                        }
                    }
                } else if app.account_notice != "" {
                    Text(content: app.account_notice, style: caption, emphasis: secondary, lines: 2)
                }
                Row(gap: 10) {
                    Spacer
                    Button(id: cancel_edit_profile, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, enabled: !app.account_busy) => app.cancel_edit_profile()
                    Button(id: save_profile, label: tr! { "zh-Hans" => "保存", "en" => "Save" }, prominence: prominent, enabled: draft.edit_nickname != "" && !app.account_busy) => app.update_profile(draft.edit_nickname, draft.edit_signature, draft.edit_gender)
                }
            }
            Watch(value: app.profile_edit_open) => draft.edit_nickname.set(app.nickname)
            Watch(value: app.profile_edit_open) => draft.edit_gender.set(app.profile_gender)
            if let Some(profile) = app.profile {
                Watch(value: app.profile_edit_open) => draft.edit_signature.set(profile.signature)
            } else {
                Watch(value: app.profile_edit_open) => draft.edit_signature.set("")
            }
            Shortcut(key: "escape") => app.cancel_edit_profile()
        }
    }
}

#[component]
pub fn playlist_edit_dialog(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Modal(width: 440) {
            Column(gap: 16, padding: 22) {
                Text(content: tr! { "zh-Hans" => "编辑歌单", "en" => "Edit Playlist" }, style: title3, bold: true)
                if let Some(list) = app.opened {
                    Row(gap: 14, align: center) {
                        if list.cover.url != "" {
                            Image(source: list.cover, width: 72, height: 72, fit: cover, corner: 10)
                        } else {
                            Image(source: "assets/cover-place.png", width: 72, height: 72, fit: cover, corner: 10)
                        }
                        Column(gap: 8, align: leading) {
                            Button(id: pick_playlist_cover, label: tr! { "zh-Hans" => "更换封面", "en" => "Change Cover" }, icon: "photo", shape: capsule, enabled: !app.playlist_edit_busy, pick: draft.cover_file, files: ".webp .gif .png .jpg .jpeg") => app.upload_playlist_cover(draft.cover_file)
                            if app.playlist_edit_busy {
                                Row(gap: 8, align: center) {
                                    Progress
                                    if app.playlist_edit_notice != "" {
                                        Text(content: app.playlist_edit_notice, style: caption, emphasis: secondary, lines: 1)
                                    }
                                }
                            } else if app.playlist_edit_notice != "" {
                                Text(content: app.playlist_edit_notice, style: caption, emphasis: secondary, lines: 2)
                            }
                        }
                        Spacer
                    }
                    Watch(value: app.playlist_edit_open) => draft.edit_playlist_name.set(list.name)
                }
                Column(gap: 6, align: leading) {
                    Text(content: tr! { "zh-Hans" => "歌单名称", "en" => "Name" }, style: caption, emphasis: secondary)
                    TextInput(id: edit_playlist_name, label: tr! { "zh-Hans" => "歌单名称", "en" => "Name" }, label_hidden: true, value: draft.edit_playlist_name, prompt: tr! { "zh-Hans" => "歌单名称", "en" => "Name" })
                }
                Column(gap: 6, align: leading) {
                    Text(content: tr! { "zh-Hans" => "歌单简介", "en" => "Description" }, style: caption, emphasis: secondary)
                    TextInput(id: edit_playlist_desc, label: tr! { "zh-Hans" => "歌单简介", "en" => "Description" }, label_hidden: true, value: draft.edit_playlist_desc, prompt: tr! { "zh-Hans" => "歌单简介", "en" => "Description" }, kind: multiline)
                }
                Row(gap: 10) {
                    Spacer
                    Button(id: cancel_edit_playlist, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, enabled: !app.playlist_edit_busy) => app.cancel_edit_playlist()
                    Button(id: save_playlist_info, label: tr! { "zh-Hans" => "保存", "en" => "Save" }, prominence: prominent, enabled: draft.edit_playlist_name != "" && !app.playlist_edit_busy) => app.update_playlist_info(draft.edit_playlist_name, draft.edit_playlist_desc)
                }
            }
            Watch(value: app.playlist_edit_open) => draft.edit_playlist_desc.set(app.opened_description)
            Shortcut(key: "escape") => app.cancel_edit_playlist()
        }
    }
}

/// In a player layout `song` is the displayed record, not a request to look
/// up whichever song happens to be current when the worker handles the tap.
#[component]
pub fn player_plugin_button(app: enji::Client, song: enji::Song) -> impl View {
    ui! {
        if app.has_player_actions {
            IconButton(id: player_plugin_actions, icon: "ellipsis", height: if window.watch { 28 } else if app.android { 48 } else { 36 }, font_size: 18, prominence: plain, label: tr! { "zh-Hans" => "正在播放的插件操作", "en" => "Now Playing Plugin Actions" }) => app.open_plugin_actions(song, true)
        }
    }
}

/// A chooser is keyed to an opening, not just to a plugin or song id. Its
/// buttons carry that token and the declaring plugin even across list edits.
#[component]
pub fn plugin_actions_dialog(app: enji::Client, song: enji::Song, player: bool, token: i64) -> impl View {
    ui! {
        Modal(width: if window.watch { 220 } else if window.tv { 720 } else { 420 }) {
            Column(gap: if window.watch { 6 } else { 12 }, padding: if window.watch { 8 } else { 20 }) {
                Column(gap: 2, align: leading) {
                    Text(content: tr! { "zh-Hans" => "插件操作", "en" => "Plugin Actions" }, style: headline, bold: true)
                    Text(content: song.name, style: subheadline, lines: 2)
                    Text(content: song.artists, style: caption, emphasis: secondary, lines: 1)
                }
                ScrollView {
                    Column(gap: 2) {
                        ForEach(items: app.plugins, key: id) |plugin| {
                            if plugin.enabled && plugin.fits {
                                if player {
                                    ForEach(items: plugin.player_actions, key: id) |item| {
                                        plugin_action_row(app: app, plugin: plugin, item: item, token: token)
                                    }
                                } else {
                                    ForEach(items: plugin.track_actions, key: id) |item| {
                                        plugin_action_row(app: app, plugin: plugin, item: item, token: token)
                                    }
                                }
                            }
                        }
                    }
                }
                Button(id: close_plugin_actions, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, role: cancel) => app.close_plugin_actions(token)
            }
            Shortcut(key: "escape") => app.close_plugin_actions(token)
        }
    }
}

#[component]
pub fn plugin_action_row(app: enji::Client, plugin: enji::Plugin, item: enji::PluginAction, token: i64) -> impl View {
    ui! {
        Button(id: run_plugin_action, label: tr! { "zh-Hans" => "{name}：{action}（{id}）", "en" => "{name}: {action} ({id})"; name: plugin.name, action: item.label, id: plugin.id }, variant: row) {
            Row(padding_x: 8, padding_y: 6) {
                Column(gap: 2, align: leading) {
                    Text(content: item.label)
                    Text(content: tr! { "zh-Hans" => "{name} · {id}", "en" => "{name} · {id}"; name: plugin.name, id: plugin.id }, style: caption, emphasis: secondary)
                }
                Spacer
            }
        } => app.run_plugin_action(plugin.id, item.id, token)
    }
}

/// Settings declared by this plugin. Submit the native control's new value on
/// its own typed command; in particular the enum option "true" stays a string.
#[component]
pub fn plugin_settings(app: enji::Client, plugin: enji::Plugin) -> impl View {
    ui! {
        Column(gap: 0, align: leading) {
            ForEach(items: plugin.switches, key: id) |setting| {
                Column(padding_y: 6) {
                    Switch(id: plugin_bool, label: setting.label, checked: setting.value, style: switch) => app.set_plugin_bool(plugin.id, setting.id, setting.value)
                }
            }
            ForEach(items: plugin.numbers, key: id) |setting| {
                Column(gap: 4, padding_y: 6, align: leading) {
                    Text(content: tr! { "zh-Hans" => "{label}：{value}", "en" => "{label}: {value}"; label: setting.label, value: setting.value })
                    Slider(id: plugin_number, label: setting.label, label_hidden: true, current: setting.position, min: 0, max: 1) => app.set_plugin_number_position(plugin.id, setting.id, setting.position)
                }
            }
            ForEach(items: plugin.choices, key: id) |setting| {
                Column(gap: 6, padding_y: 6, align: leading) {
                    Text(content: setting.label)
                    Flow(gap: 6) {
                        ForEach(items: setting.options, key: value) |option| {
                            if option.value == setting.value {
                                Button(id: plugin_option_selected, label: tr! { "zh-Hans" => "{option}（已选）", "en" => "{option} (selected)"; option: option.value }, icon: "checkmark", shape: chip, prominence: prominent) => app.set_plugin_choice(plugin.id, setting.id, option.value)
                            } else {
                                Button(id: plugin_option, label: option.value, shape: chip) => app.set_plugin_choice(plugin.id, setting.id, option.value)
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Show declared write access before installing, updating or enabling a
/// plugin, rather than only after the plugin is already running.
#[component]
pub fn plugin_permissions(playback: bool, gain: bool) -> impl View {
    ui! {
        if playback || gain {
            Column(gap: 2, align: leading) {
                if playback {
                    Text(content: tr! { "zh-Hans" => "可控制播放", "en" => "Can control playback" }, style: caption, bold: true)
                }
                if gain {
                    Text(content: tr! { "zh-Hans" => "可建议单曲增益", "en" => "Can suggest per-track gain" }, style: caption, bold: true)
                }
            }
        }
    }
}

/// The installed plugins and what the market lists, over the settings.
#[component]
pub fn plugins_dialog(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Modal(width: if window.tv { 1000 } else { 560 }) {
            Column(gap: if window.watch { 8 } else { 14 }, padding_x: if window.watch { 16 } else { 22 }, padding_y: if window.watch { 24 } else { 22 }) {
                if window.watch {
                    Text(content: tr! { "zh-Hans" => "插件", "en" => "Plugins" }, style: headline, bold: true)
                } else {
                    Row(gap: 8, align: center) {
                        Text(content: tr! { "zh-Hans" => "插件", "en" => "Plugins" }, style: title3, bold: true)
                        Spacer
                        if !window.tv && !draft.plugins_filter_open {
                            IconButton(id: open_plugins_dialog_filter, icon: "magnifyingglass", font_size: 15, height: 30, prominence: plain, label: tr! { "zh-Hans" => "筛选插件", "en" => "Filter Plugins" }) => draft.plugins_filter_open.set(true)
                        }
                    }
                }
                if !window.tv && !window.watch && draft.plugins_filter_open {
                    Row(gap: 6, align: center) {
                        Search(id: plugins_dialog_filter_input, value: draft.plugins_filter, prompt: tr! { "zh-Hans" => "筛选插件", "en" => "Filter plugins" }, height: 34, font_size: 13, auto_focus: true)
                        IconButton(id: close_plugins_dialog_filter, icon: "xmark", font_size: 14, height: 28, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.plugins_filter_open.set(false)
                    }
                }
                Column {
                    if draft.plugins_filter == "" {
                        ScrollView {
                            Column(gap: 18) {
                                if app.has_plugins {
                                    Column(gap: 0) {
                                        ForEach(items: app.plugins, key: id) |plugin| {
                                            plugin_dialog_row(app: app, plugin: plugin)
                                        }
                                    }
                                }
                                Column(gap: 6) {
                                    Row(gap: 6, align: center) {
                                        Text(content: tr! { "zh-Hans" => "插件商店", "en" => "Plugin Market" }, style: footnote, bold: true, emphasis: secondary)
                                        Spacer
                                        if !app.offers_loading {
                                            IconButton(id: refresh_plugin_market, icon: "arrow.clockwise", label: tr! { "zh-Hans" => "刷新插件目录", "en" => "Refresh Catalog" }, prominence: plain) => app.load_offers()
                                        }
                                    }
                                    Column(gap: 0, skeleton: app.offers_loading, skeleton_count: 4) {
                                        ForEach(items: app.offers, key: id) |offer| {
                                            offer_dialog_row(app: app, offer: offer)
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        Query(id: plugins_dialog_filter_query, query: app.filter_plugins(draft.plugins_filter)) |res| {
                            Column(gap: 4) {
                                Row(padding_y: 2, align: center) {
                                    Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                    Spacer
                                }
                                if res.matched > 0 {
                                    ScrollView {
                                        Column(gap: 8) {
                                            Column(gap: 0) {
                                                ForEach(items: res.plugins, key: id) |plugin| {
                                                    plugin_dialog_row(app: app, plugin: plugin)
                                                }
                                            }
                                            Column(gap: 0) {
                                                ForEach(items: res.offers, key: id) |offer| {
                                                    offer_dialog_row(app: app, offer: offer)
                                                }
                                            }
                                        }
                                    }
                                } else {
                                    Column(gap: 8, padding_y: 32, align: center) {
                                        Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                        Button(id: clear_plugins_dialog_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 30) => draft.plugins_filter.set("")
                                    }
                                }
                            }
                        }
                    }
                }
                Row(gap: 10) {
                    if !window.tv && !window.watch {
                        Button(id: import_plugin, label: tr! { "zh-Hans" => "导入插件…", "en" => "Import Plugin…" }, icon: "plus", pick: draft.plugin_file, files: ".enj") => app.import_plugin(draft.plugin_file)
                    }
                    Spacer
                    Button(id: close_plugins, label: tr! { "zh-Hans" => "完成", "en" => "Done" }, prominence: prominent) => app.close_plugins()
                }
            }
            if !window.tv && !window.watch {
                Shortcut(key: "cmd+f") => draft.plugins_filter_open.set(true)
                Shortcut(key: "escape", enabled: draft.plugins_filter_open) => draft.plugins_filter_open.set(false)
            }
            Shortcut(key: "escape", enabled: !draft.plugins_filter_open) => app.close_plugins()
            if !draft.plugins_filter_open {
                Watch(value: true) => draft.plugins_filter.set("")
            }
        }
    }
}

#[component]
pub fn plugin_dialog_row(app: enji::Client, plugin: enji::Plugin) -> impl View {
    ui! {
        Column(gap: 0) {
            Row(gap: 12, padding_y: 8, align: center) {
                Column(gap: 2, align: leading) {
                    Text(content: tr! { "zh-Hans" => "{name} {version}", "en" => "{name} {version}"; name: plugin.name, version: plugin.version })
                    Text(content: plugin.description, style: caption, emphasis: secondary, lines: 2)
                    plugin_permissions(playback: plugin.playback_control, gain: plugin.audio_gain)
                    if !plugin.fits {
                        Text(content: tr! { "zh-Hans" => "仅支持 {platforms}", "en" => "{platforms} only"; platforms: plugin.platforms }, style: caption, emphasis: tertiary)
                    }
                }
                Spacer
                Switch(id: plugin_enabled, label: plugin.name, label_hidden: true, checked: plugin.enabled, style: switch) => app.set_plugin_enabled(plugin.id, plugin.enabled)
                IconButton(id: remove_plugin, icon: "trash", font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "删除插件", "en" => "Remove Plugin" }) => app.remove_plugin(plugin.id)
            }
            if plugin.fits {
                plugin_settings(app: app, plugin: plugin)
            }
        }
    }
}

#[component]
pub fn offer_dialog_row(app: enji::Client, offer: enji::Offer) -> impl View {
    ui! {
        Row(gap: 12, padding_y: 8, align: center) {
            Column(gap: 2, align: leading) {
                Text(content: tr! { "zh-Hans" => "{name} {version}", "en" => "{name} {version}"; name: offer.name, version: offer.version })
                Text(content: offer.description, style: caption, emphasis: secondary, lines: 2)
                plugin_permissions(playback: offer.playback_control, gain: offer.audio_gain)
                if !offer.fits {
                    Text(content: tr! { "zh-Hans" => "仅支持 {platforms}", "en" => "{platforms} only"; platforms: offer.platforms }, style: caption, emphasis: tertiary)
                }
            }
            Spacer
            if offer.installed && !offer.newer {
                Text(content: tr! { "zh-Hans" => "已安装", "en" => "Installed" }, style: caption, emphasis: secondary)
            } else if offer.newer {
                Button(id: update_plugin, label: tr! { "zh-Hans" => "更新", "en" => "Update" }, shape: capsule) => app.install_plugin(offer.id)
            } else {
                Button(id: install_plugin, label: tr! { "zh-Hans" => "安装", "en" => "Install" }, shape: capsule, prominence: prominent) => app.install_plugin(offer.id)
            }
        }
    }
}

/// Deleting one of the account's playlists, which cannot be undone.
#[component]
pub fn delete_dialog(app: enji::Client, list: enji::Playlist) -> impl View {
    ui! {
        if window.watch {
            watch_delete_dialog(app: app, list: list)
        } else {
            Modal(width: 360) {
                Column(gap: 16, padding: 22) {
                    Column(gap: 6, align: leading) {
                        Text(content: tr! { "zh-Hans" => "删除歌单「{name}」？", "en" => "Delete “{name}”?"; name: list.name }, style: title3, bold: true)
                        Text(content: tr! { "zh-Hans" => "删除后不能恢复。", "en" => "This cannot be undone." }, style: subheadline, emphasis: secondary)
                    }
                    Row(gap: 10) {
                        Spacer
                        Button(id: cancel_delete, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }) => app.cancel_delete()
                        Button(id: confirm_delete, label: tr! { "zh-Hans" => "删除", "en" => "Delete" }, role: destructive, prominence: prominent) => app.confirm_delete()
                    }
                }
                Shortcut(key: "escape") => app.cancel_delete()
            }
        }
    }
}

#[component]
pub fn watch_delete_dialog(app: enji::Client, list: enji::Playlist) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 10, variant: watch_modal) {
                    Text(content: tr! { "zh-Hans" => "删除歌单「{name}」？", "en" => "Delete “{name}”?"; name: list.name }, style: headline, bold: true)
                    Text(content: tr! { "zh-Hans" => "删除后不能恢复。", "en" => "This cannot be undone." }, style: caption, emphasis: secondary)
                    Button(id: confirm_delete, label: tr! { "zh-Hans" => "删除", "en" => "Delete" }, role: destructive, prominence: prominent, width: fill) => app.confirm_delete()
                    Button(id: cancel_delete, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, width: fill) => app.cancel_delete()
                }
            }
            Shortcut(key: "escape") => app.cancel_delete()
        }
    }
}

/// Deleting a downloaded local audio file, which cannot be undone.
#[component]
pub fn delete_download_dialog(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_delete_download_dialog(app: app)
        } else {
            Modal(width: 360) {
                Column(gap: 16, padding: 22) {
                    Column(gap: 6, align: leading) {
                        Text(content: tr! { "zh-Hans" => "删除本地文件？", "en" => "Delete Local File?" }, style: title3, bold: true)
                        Text(content: tr! { "zh-Hans" => "将从设备中删除《{title}》的本地音频文件。", "en" => "This will delete the local audio file for “{title}” from this device."; title: app.delete_download_title }, style: subheadline, emphasis: secondary)
                    }
                    Row(gap: 10) {
                        Spacer
                        Button(id: cancel_delete_download, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }) => app.cancel_delete_download()
                        Button(id: confirm_delete_download, label: tr! { "zh-Hans" => "删除", "en" => "Delete" }, role: destructive, prominence: prominent) => app.confirm_delete_download()
                    }
                }
                Shortcut(key: "escape") => app.cancel_delete_download()
            }
        }
    }
}

#[component]
pub fn watch_delete_download_dialog(app: enji::Client) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 10, variant: watch_modal) {
                    Text(content: tr! { "zh-Hans" => "删除本地文件？", "en" => "Delete Local File?" }, style: headline, bold: true)
                    Text(content: tr! { "zh-Hans" => "将从设备中删除《{title}》的本地音频文件。", "en" => "This will delete the local audio file for “{title}” from this device."; title: app.delete_download_title }, style: caption, emphasis: secondary)
                    Button(id: confirm_delete_download, label: tr! { "zh-Hans" => "删除", "en" => "Delete" }, role: destructive, prominence: prominent, width: fill) => app.confirm_delete_download()
                    Button(id: cancel_delete_download, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, width: fill) => app.cancel_delete_download()
                }
            }
            Shortcut(key: "escape") => app.cancel_delete_download()
        }
    }
}

/// A newer Enji release found from the update mirror or GitHub.
#[component]
pub fn update_dialog(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_update_dialog(app: app)
        } else {
            Modal(width: if window.tv { 680 } else { 460 }) {
                Column(gap: 16, padding: 22) {
                    Column(gap: 4, align: leading) {
                        Text(content: tr! { "zh-Hans" => "发现新版本 v{version}", "en" => "New Version v{version}"; version: app.update_version }, style: title3, bold: true)
                        Text(content: tr! { "zh-Hans" => "当前版本 v{current}", "en" => "Current v{current}"; current: window.app_version }, style: subheadline, emphasis: secondary)
                    }
                    if app.update_notes != "" {
                        Column(height: 220) {
                            ScrollView {
                                Column(padding_y: 4, align: leading) {
                                    Text(content: app.update_notes, style: subheadline)
                                }
                            }
                        }
                    }
                    if app.update_stage == "downloading" {
                        Column(gap: 6) {
                            Progress(value: app.update_progress, total: 1, label: tr! { "zh-Hans" => "下载进度", "en" => "Download Progress" })
                            Row(gap: 8, align: center) {
                                Text(content: app.update_asset_name, style: caption, emphasis: secondary, lines: 1)
                                Spacer
                                Text(content: app.update_progress_text, style: caption, emphasis: secondary, lines: 1)
                            }
                        }
                    } else if app.update_stage == "verifying" {
                        Row(gap: 10, align: center) {
                            Progress(label: tr! { "zh-Hans" => "正在校验完整性…", "en" => "Verifying integrity…" })
                            Spacer
                        }
                    } else if app.update_stage == "installing" {
                        Row(gap: 10, align: center) {
                            Progress(label: tr! { "zh-Hans" => "正在准备更新…", "en" => "Preparing update…" })
                            Spacer
                        }
                    } else if app.update_status_text != "" {
                        Text(content: app.update_status_text, style: caption, emphasis: secondary)
                    }
                    Row(gap: 10, align: center) {
                        if app.update_stage == "downloading" || app.update_stage == "verifying" {
                            Spacer
                            Button(id: cancel_update_download, label: tr! { "zh-Hans" => "取消下载", "en" => "Cancel" }, role: cancel) => app.cancel_update_download()
                            Button(id: dismiss_update_downloading, label: tr! { "zh-Hans" => "后台下载", "en" => "Hide" }) => app.dismiss_update_modal()
                        } else if app.update_stage == "installing" {
                            Spacer
                            Button(id: dismiss_update_installing, label: tr! { "zh-Hans" => "关闭", "en" => "Close" }) => app.dismiss_update_modal()
                        } else if app.update_stage == "ready" || app.update_stage == "saved" {
                            Spacer
                            Button(id: dismiss_update_ready, label: tr! { "zh-Hans" => "稍后", "en" => "Later" }) => app.dismiss_update_modal()
                            Button(id: apply_update, label: app.update_action_label, icon: "arrow.down.circle", prominence: prominent) => app.apply_downloaded_update()
                        } else {
                            if app.update_can_download && app.github_link_supported {
                                Button(id: open_update_release_secondary, label: tr! { "zh-Hans" => "GitHub", "en" => "GitHub" }, icon: "arrow.up.right.square") => app.open_update_release()
                            }
                            Spacer
                            Button(id: dismiss_update, label: tr! { "zh-Hans" => "稍后", "en" => "Later" }) => app.dismiss_update_modal()
                            if app.update_can_download {
                                if app.update_stage == "error" {
                                    Button(id: retry_update_download, label: tr! { "zh-Hans" => "重试下载", "en" => "Retry Download" }, icon: "arrow.clockwise", prominence: prominent) => app.start_update_download()
                                } else {
                                    Button(id: start_update_download, label: app.update_download_label, icon: "arrow.down.circle", prominence: prominent) => app.start_update_download()
                                }
                            } else if app.github_link_supported {
                                Button(id: open_update_release, label: tr! { "zh-Hans" => "前往 GitHub 下载", "en" => "Download on GitHub" }, icon: "arrow.up.right.square", prominence: prominent) => app.open_update_release()
                            }
                        }
                    }
                }
                Shortcut(key: "escape") => app.dismiss_update_modal()
            }
        }
    }
}

#[component]
pub fn watch_update_dialog(app: enji::Client) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 10, variant: watch_modal) {
                    Text(content: tr! { "zh-Hans" => "发现新版本 v{version}", "en" => "New Version v{version}"; version: app.update_version }, style: headline, bold: true)
                    Text(content: tr! { "zh-Hans" => "当前版本 v{current}", "en" => "Current v{current}"; current: window.app_version }, style: caption, emphasis: secondary)
                    if app.update_notes != "" {
                        Text(content: app.update_notes, style: caption)
                    }
                    Button(id: dismiss_update, label: tr! { "zh-Hans" => "知道了", "en" => "OK" }, prominence: prominent, width: fill) => app.dismiss_update_modal()
                }
            }
            Shortcut(key: "escape") => app.dismiss_update_modal()
        }
    }
}

/// One comment item shared by the playing song's panel and the album comments modal.
#[component]
pub fn comment_row(
    app: enji::Client,
    comment: enji::Comment,
    #[session] draft: MainDraft,
) -> impl View {
    ui! {
        if window.tv {
            Button(id: tv_comment_item, label: comment.user, variant: row, width: fill) {
                Row(gap: 14, padding_x: 12, padding_y: 10, align: top) {
                    Image(source: comment.avatar, width: if window.short { 36 } else { 44 }, height: if window.short { 36 } else { 44 }, fit: cover, corner: if window.short { 18 } else { 22 })
                    Column(gap: 6, align: leading) {
                        Row(gap: 8, align: center) {
                            Text(content: comment.user, style: subheadline, emphasis: secondary, lines: 1)
                            Spacer
                            Label(title: comment.likes, icon: "heart", style: caption)
                        }
                        Text(content: comment.content)
                        Text(content: comment.time, style: caption, emphasis: tertiary)
                    }
                }
            } => draft.tv_focused_comment.set(comment.id)
        } else {
            Row(gap: 12, align: top) {
                Image(source: comment.avatar, width: 36, height: 36, fit: cover, corner: 18)
                Column(gap: 4, align: leading) {
                    Row(gap: 8, align: center) {
                        Text(content: comment.user, style: subheadline, emphasis: secondary, lines: 1)
                        Spacer
                        Label(title: comment.likes, icon: "heart", style: caption)
                    }
                    Text(content: comment.content, selectable: true)
                    Row(gap: 8, align: center) {
                        Text(content: comment.time, style: caption, emphasis: tertiary)
                        Spacer
                        if !window.watch {
                            Stack(variant: quiet) {
                                IconButton(
                                    id: copy_comment,
                                    icon: "square.on.square",
                                    height: 24,
                                    font_size: 12,
                                    prominence: plain,
                                    label: tr! { "zh-Hans" => "复制评论", "en" => "Copy Comment" }
                                ) => app.copy_text(CopyKind::Comment, comment.content)
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The playing song's comments, the most liked first.
#[component]
pub fn comments_panel(app: enji::Client) -> impl View {
    ui! {
        ScrollView(indicators: hidden) {
            Column(gap: 20, padding_x: 14, padding_y: 88) {
                Text(content: tr! { "zh-Hans" => "评论 {count}", "en" => "Comments {count}"; count: app.comments_total }, style: title2, bold: true)
                Column(gap: 20, skeleton: app.comments_loading && app.comments_total == 0, skeleton_count: 5) {
                    ForEach(items: app.comments, key: id) |comment| {
                        comment_row(app: app, comment: comment)
                    }
                }
                if app.comments_loading && app.comments_total > 0 {
                    Progress(label: tr! { "zh-Hans" => "正在加载评论", "en" => "Loading comments" })
                } else if app.comments_more {
                    Button(id: more_comments, label: tr! { "zh-Hans" => "更多评论", "en" => "More Comments" }) => app.more_comments()
                }
            }
        }
    }
}

/// The open album's comments in a modal sheet.
#[component]
pub fn album_comments_dialog(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_album_comments_dialog(app: app)
        } else {
            Modal(width: if window.tv { 860 } else if window.compact { 360 } else { 520 }) {
                Column(gap: 14, padding: 22) {
                    Row(gap: 10, align: center) {
                        if app.album_comments_total > 0 {
                            Text(content: tr! { "zh-Hans" => "评论 {count}", "en" => "Comments {count}"; count: app.album_comments_total }, style: title3, bold: true)
                        } else {
                            Text(content: tr! { "zh-Hans" => "评论", "en" => "Comments" }, style: title3, bold: true)
                        }
                        Spacer
                        IconButton(id: close_album_comments, icon: "xmark", prominence: plain, label: tr! { "zh-Hans" => "关闭", "en" => "Close" }) => app.close_album_comments()
                    }
                    Column(height: if window.short { 240 } else if window.compact { 420 } else { 480 }) {
                        if !app.album_comments_loading && !app.album_has_comments {
                            Column(padding_y: 80, align: center) {
                                Text(content: tr! { "zh-Hans" => "暂无评论", "en" => "No Comments Yet" }, emphasis: secondary)
                            }
                        } else {
                            ScrollView {
                                Column(gap: 18, padding_y: 4) {
                                    Column(gap: 18, skeleton: app.album_comments_loading && !app.album_has_comments, skeleton_count: 5) {
                                        ForEach(items: app.album_comments, key: id) |comment| {
                                            comment_row(app: app, comment: comment)
                                        }
                                    }
                                    if app.album_comments_loading && app.album_has_comments {
                                        Progress(label: tr! { "zh-Hans" => "正在加载评论", "en" => "Loading comments" })
                                    } else if app.album_comments_more {
                                        Button(id: more_album_comments, label: tr! { "zh-Hans" => "更多评论", "en" => "More Comments" }) => app.more_album_comments()
                                    }
                                }
                            }
                        }
                    }
                }
                Shortcut(key: "escape") => app.close_album_comments()
            }
        }
    }
}

#[component]
pub fn watch_album_comments_dialog(app: enji::Client) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 10, variant: watch_modal) {
                    Text(content: tr! { "zh-Hans" => "评论", "en" => "Comments" }, style: headline, bold: true)
                    if !app.album_comments_loading && !app.album_has_comments {
                        Text(content: tr! { "zh-Hans" => "暂无评论", "en" => "No Comments Yet" }, style: caption, emphasis: secondary)
                    } else {
                        Column(gap: 12, skeleton: app.album_comments_loading && !app.album_has_comments, skeleton_count: 3) {
                            ForEach(items: app.album_comments, key: id) |comment| {
                                Column(gap: 2, align: leading) {
                                    Text(content: comment.user, style: caption, emphasis: secondary, lines: 1)
                                    Text(content: comment.content, style: caption)
                                }
                            }
                        }
                        if app.album_comments_loading && app.album_has_comments {
                            Progress(label: tr! { "zh-Hans" => "正在加载评论", "en" => "Loading comments" })
                        } else if app.album_comments_more {
                            Button(id: watch_more_album_comments, label: tr! { "zh-Hans" => "更多评论", "en" => "More Comments" }, width: fill) => app.more_album_comments()
                        }
                    }
                    Button(id: watch_close_album_comments, label: tr! { "zh-Hans" => "关闭", "en" => "Close" }, width: fill) => app.close_album_comments()
                }
            }
            Shortcut(key: "escape") => app.close_album_comments()
        }
    }
}

/// Choose one artist from a multi-artist song to open their page.
#[component]
pub fn artist_picker_dialog(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_artist_picker_dialog(app: app)
        } else {
            Modal(width: if window.tv { 520 } else { 360 }) {
                Column(gap: 14, padding: 22) {
                    Text(content: tr! { "zh-Hans" => "选择歌手", "en" => "Choose Artist" }, style: title3, bold: true)
                    ScrollView {
                        Column(gap: 2) {
                            ForEach(items: app.artist_picker_items, key: id) |artist| {
                                Button(id: pick_artist, label: artist.name, variant: row, width: fill) {
                                    Row(gap: 10, padding_x: 10, padding_y: 10, align: center) {
                                        Text(content: artist.name, lines: 1)
                                        Spacer
                                        Stack(variant: quiet) {
                                            Label(title: artist.name, icon: "chevron.right", display: icon, font_size: 12)
                                        }
                                    }
                                } => app.pick_artist(artist.id)
                            }
                        }
                    }
                    Row {
                        Spacer
                        Button(id: close_artist_picker, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, role: cancel) => app.close_artist_picker()
                    }
                }
                Shortcut(key: "escape") => app.close_artist_picker()
            }
        }
    }
}

#[component]
pub fn watch_artist_picker_dialog(app: enji::Client) -> impl View {
    ui! {
        Modal(width: 220) {
            ScrollView {
                Column(gap: 8, variant: watch_modal) {
                    Text(content: tr! { "zh-Hans" => "选择歌手", "en" => "Choose Artist" }, style: headline, bold: true)
                    ForEach(items: app.artist_picker_items, key: id) |artist| {
                        Button(id: watch_pick_artist, label: artist.name, variant: row, width: fill) {
                            Row(gap: 8, padding_x: 8, padding_y: 6, align: center) {
                                Text(content: artist.name, lines: 1)
                                Spacer
                            }
                        } => app.pick_artist(artist.id)
                    }
                    Button(id: watch_close_artist_picker, label: tr! { "zh-Hans" => "取消", "en" => "Cancel" }, width: fill) => app.close_artist_picker()
                }
            }
            Shortcut(key: "escape") => app.close_artist_picker()
        }
    }
}

/// The playing song's album and singer.
#[component]
pub fn details_panel(app: enji::Client) -> impl View {
    ui! {
        ScrollView(indicators: hidden) {
            Column(gap: 22, padding_x: 14, padding_y: 88, skeleton: app.details_loading) {
                if let Some(details) = app.details {
                    if app.netease && details.album_id > 0 {
                        Button(id: details_album, label: details.album, variant: bare, cursor: pointer) {
                            Row(gap: 16, align: center) {
                                Image(source: details.album_cover, width: 96, height: 96, fit: cover, corner: 10)
                                Column(gap: 4, align: leading) {
                                    Text(content: details.album, style: title3, bold: true, lines: 2)
                                    Text(content: details.released, style: caption, emphasis: secondary)
                                    Text(content: details.company, style: caption, emphasis: secondary)
                                }
                            }
                        } => app.open_album(details.album_id)
                    } else {
                        Row(gap: 16, align: center) {
                            Image(source: details.album_cover, width: 96, height: 96, fit: cover, corner: 10)
                            Column(gap: 4, align: leading) {
                                Text(content: details.album, style: title3, bold: true, lines: 2)
                                Text(content: details.released, style: caption, emphasis: secondary)
                                Text(content: details.company, style: caption, emphasis: secondary)
                            }
                        }
                    }
                    if details.album_description != "" {
                        Text(content: details.album_description, style: callout, emphasis: secondary)
                    }
                    if app.netease && details.artist_id > 0 {
                        Button(id: details_artist, label: details.artist, variant: bare, cursor: pointer) {
                            Row(gap: 16, align: center) {
                                Image(source: details.artist_picture, width: 64, height: 64, fit: cover, corner: 32)
                                Text(content: details.artist, style: title3, bold: true)
                            }
                        } => app.open_detail_artists()
                    } else {
                        Row(gap: 16, align: center) {
                            Image(source: details.artist_picture, width: 64, height: 64, fit: cover, corner: 32)
                            Text(content: details.artist, style: title3, bold: true)
                        }
                    }
                    if details.artist_description != "" {
                        Text(content: details.artist_description, style: callout, emphasis: secondary)
                    }
                }
            }
        }
    }
}

// MARK: - Settings

/// A runtime list of providers cannot be a static enum Picker. Only offer the
/// single-choice buttons when there is an alternative to the built-in provider.
#[component]
pub fn loudness_settings(app: enji::Client) -> impl View {
    ui! {
        if window.watch {
            watch_loudness_settings(app: app)
        } else {
            Column(gap: 0) {
                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                    Column(width: 22, align: center) {
                        Stack(variant: quiet) {
                            Label(title: tr! { "zh-Hans" => "响度归一化", "en" => "Loudness Normalization" }, icon: "waveform", display: icon, font_size: 15)
                        }
                    }
                    Text(content: tr! { "zh-Hans" => "响度归一化", "en" => "Loudness Normalization" })
                    Spacer
                    Switch(id: loudness_enabled, label: tr! { "zh-Hans" => "响度归一化", "en" => "Loudness Normalization" }, label_hidden: true, checked: app.loudness_enabled, style: switch) => app.set_loudness_enabled(app.loudness_enabled)
                }
                Column(gap: 6, padding_x: 16, padding_y: 10, align: leading) {
                    Text(content: tr! { "zh-Hans" => "让歌曲之间的音量更接近。更改从下次播放起生效，位完美输出不作调整。", "en" => "Keep songs at a similar volume. Changes apply the next time playback starts. Bit-perfect output is unchanged." }, style: caption, emphasis: secondary)
                    if app.loudness_enabled {
                        Text(content: tr! { "zh-Hans" => "未知响度在后台测量，不会为此下载歌曲。", "en" => "Unknown loudness is measured in the background without downloading music just for analysis." }, style: caption, emphasis: secondary)
                        if app.has_gain_plugins {
                            Column(gap: 8, padding_y: 4, align: leading) {
                                Text(content: tr! { "zh-Hans" => "响度处理方式", "en" => "Normalization Method" }, style: subheadline, bold: true)
                                Flow(gap: 6) {
                                    if app.loudness_provider == "" {
                                        Button(id: gain_builtin_selected, label: tr! { "zh-Hans" => "内置（已选）", "en" => "Built-in (selected)" }, icon: "checkmark", shape: chip, prominence: prominent) => app.set_loudness_provider("")
                                    } else {
                                        Button(id: gain_builtin, label: tr! { "zh-Hans" => "内置", "en" => "Built-in" }, shape: chip) => app.set_loudness_provider("")
                                    }
                                    ForEach(items: app.plugins, key: id) |plugin| {
                                        if plugin.enabled && plugin.fits && plugin.audio_gain {
                                            if app.loudness_provider == plugin.id {
                                                Button(id: gain_plugin_selected, label: tr! { "zh-Hans" => "{name}（已选）", "en" => "{name} (selected)"; name: plugin.name }, icon: "checkmark", shape: chip, prominence: prominent) => app.set_loudness_provider(plugin.id)
                                            } else {
                                                Button(id: gain_plugin, label: plugin.name, shape: chip) => app.set_loudness_provider(plugin.id)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn watch_loudness_settings(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 8, align: leading) {
            Switch(id: loudness_enabled, label: tr! { "zh-Hans" => "响度归一化", "en" => "Loudness Normalization" }, checked: app.loudness_enabled, style: switch) => app.set_loudness_enabled(app.loudness_enabled)
            Text(content: tr! { "zh-Hans" => "让歌曲之间的音量更接近。更改从下次播放起生效，位完美输出不作调整。", "en" => "Keep songs at a similar volume. Changes apply the next time playback starts. Bit-perfect output is unchanged." }, style: caption, emphasis: secondary)
            if app.loudness_enabled {
                Text(content: tr! { "zh-Hans" => "未知响度在后台测量，不会为此下载歌曲。", "en" => "Unknown loudness is measured in the background without downloading music just for analysis." }, style: caption, emphasis: secondary)
                if app.has_gain_plugins {
                    Text(content: tr! { "zh-Hans" => "响度处理方式", "en" => "Normalization Method" }, style: subheadline, bold: true)
                    Flow(gap: 6) {
                        if app.loudness_provider == "" {
                            Button(id: gain_builtin_selected, label: tr! { "zh-Hans" => "内置（已选）", "en" => "Built-in (selected)" }, icon: "checkmark", shape: chip, prominence: prominent) => app.set_loudness_provider("")
                        } else {
                            Button(id: gain_builtin, label: tr! { "zh-Hans" => "内置", "en" => "Built-in" }, shape: chip) => app.set_loudness_provider("")
                        }
                        ForEach(items: app.plugins, key: id) |plugin| {
                            if plugin.enabled && plugin.fits && plugin.audio_gain {
                                if app.loudness_provider == plugin.id {
                                    Button(id: gain_plugin_selected, label: tr! { "zh-Hans" => "{name}（已选）", "en" => "{name} (selected)"; name: plugin.name }, icon: "checkmark", shape: chip, prominence: prominent) => app.set_loudness_provider(plugin.id)
                                } else {
                                    Button(id: gain_plugin, label: plugin.name, shape: chip) => app.set_loudness_provider(plugin.id)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The settings in classic cards with push subpages for each category.
#[component]
pub fn settings_page(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        if window.watch {
            watch_settings_list(app: app)
        } else {
            Stack {
                Navigation(id: settings_navigation, path: draft.settings_path) {
                ScrollView(restore_key: "settings") {
                    Column(gap: 20, padding_x: if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 18 } else { 32 }, padding_y: if window.tv { 24 } else if window.compact { 18 } else { 32 }) {
                        if window.tv {
                            if window.short {
                                Text(content: tr! { "zh-Hans" => "设置", "en" => "Settings" }, style: title2, bold: true)
                            }
                        } else {
                            Text(content: tr! { "zh-Hans" => "设置", "en" => "Settings" }, style: large_title)
                        }
                        if app.netease {
                            Stack(variant: card) {
                                settings_account_entry(app: app)
                            }
                        }
                        Stack(variant: card) {
                            Column(gap: 0) {
                                NavLink(id: settings_playback, route: SettingsRoute::Playback) {
                                    Row(gap: if window.tv && !window.short { 18 } else { 12 }, align: center) {
                                        Column(width: if window.tv && !window.short { 36 } else { 22 }, align: center) {
                                            Stack(variant: quiet) {
                                                if window.tv && !window.short {
                                                    Label(title: tr! { "zh-Hans" => "播放与音频", "en" => "Playback & Audio" }, icon: "headphones", display: icon, font_size: 26)
                                                } else {
                                                    Label(title: tr! { "zh-Hans" => "播放与音频", "en" => "Playback & Audio" }, icon: "headphones", display: icon, font_size: 15)
                                                }
                                            }
                                        }
                                        Text(content: tr! { "zh-Hans" => "播放与音频", "en" => "Playback & Audio" })
                                    }
                                }
                                Column(padding_x: 16) { Divider }
                                NavLink(id: settings_lyrics, route: SettingsRoute::Lyrics) {
                                    Row(gap: if window.tv && !window.short { 18 } else { 12 }, align: center) {
                                        Column(width: if window.tv && !window.short { 36 } else { 22 }, align: center) {
                                            Stack(variant: quiet) {
                                                if window.tv && !window.short {
                                                    Label(title: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }, icon: "quote.bubble", display: icon, font_size: 26)
                                                } else {
                                                    Label(title: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }, icon: "quote.bubble", display: icon, font_size: 15)
                                                }
                                            }
                                        }
                                        Text(content: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" })
                                    }
                                }
                                if (app.desktop_lyrics_supported || app.desktop_style_supported) && !window.tv {
                                    Column(padding_x: 16) { Divider }
                                    NavLink(id: settings_desktop_lyrics, route: SettingsRoute::DesktopLyrics) {
                                        Row(gap: 12, align: center) {
                                            Column(width: 22, align: center) {
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" }, icon: "captions.bubble", display: icon, font_size: 15)
                                                }
                                            }
                                            Text(content: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" })
                                        }
                                    }
                                }
                                if !window.tv {
                                    Column(padding_x: 16) { Divider }
                                    NavLink(id: settings_local_music, route: SettingsRoute::LocalMusic) {
                                        Row(gap: 12, align: center) {
                                            Column(width: 22, align: center) {
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, icon: "folder", display: icon, font_size: 15)
                                                }
                                            }
                                            Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" })
                                        }
                                    }
                                }
                                Column(padding_x: 16) { Divider }
                                NavLink(id: settings_appearance, route: SettingsRoute::Appearance) {
                                    Row(gap: if window.tv && !window.short { 18 } else { 12 }, align: center) {
                                        Column(width: if window.tv && !window.short { 36 } else { 22 }, align: center) {
                                            Stack(variant: quiet) {
                                                if window.tv && !window.short {
                                                    Label(title: tr! { "zh-Hans" => "外观与语言", "en" => "Appearance & Language" }, icon: "paintpalette", display: icon, font_size: 26)
                                                } else {
                                                    Label(title: tr! { "zh-Hans" => "外观与语言", "en" => "Appearance & Language" }, icon: "paintpalette", display: icon, font_size: 15)
                                                }
                                            }
                                        }
                                        Text(content: tr! { "zh-Hans" => "外观与语言", "en" => "Appearance & Language" })
                                    }
                                }
                                if app.fonts_available && !window.tv {
                                    Column(padding_x: 16) { Divider }
                                    NavLink(id: settings_fonts, route: SettingsRoute::Fonts) {
                                        Row(gap: 12, align: center) {
                                            Column(width: 22, align: center) {
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "字体", "en" => "Fonts" }, icon: "textformat", display: icon, font_size: 15)
                                                }
                                            }
                                            Text(content: tr! { "zh-Hans" => "字体", "en" => "Fonts" })
                                        }
                                    }
                                }
                                if app.mini_window_supported {
                                    Column(padding_x: 16) { Divider }
                                    NavLink(id: settings_mini_window, route: SettingsRoute::MiniWindow) {
                                        Row(gap: 12, align: center) {
                                            Column(width: 22, align: center) {
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" }, icon: "pip.enter", display: icon, font_size: 15)
                                                }
                                            }
                                            Text(content: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" })
                                        }
                                    }
                                }
                                if window.keyboard && !window.tv {
                                    Column(padding_x: 16) { Divider }
                                    NavLink(id: settings_keys, route: SettingsRoute::Keys) {
                                        Row(gap: 12, align: center) {
                                            Column(width: 22, align: center) {
                                                Stack(variant: quiet) {
                                                    Label(title: tr! { "zh-Hans" => "快捷键", "en" => "Keyboard Shortcuts" }, icon: "keyboard", display: icon, font_size: 15)
                                                }
                                            }
                                            Text(content: tr! { "zh-Hans" => "快捷键", "en" => "Keyboard Shortcuts" })
                                        }
                                    }
                                }
                            }
                        }
                        Stack(variant: card) {
                            Column(gap: 0) {
                                NavLink(id: settings_features, route: SettingsRoute::Features) {
                                    Row(gap: if window.tv && !window.short { 18 } else { 12 }, align: center) {
                                        Column(width: if window.tv && !window.short { 36 } else { 22 }, align: center) {
                                            Stack(variant: quiet) {
                                                if window.tv && !window.short {
                                                    Label(title: tr! { "zh-Hans" => "可选功能", "en" => "Optional Features" }, icon: "switch.2", display: icon, font_size: 26)
                                                } else {
                                                    Label(title: tr! { "zh-Hans" => "可选功能", "en" => "Optional Features" }, icon: "switch.2", display: icon, font_size: 15)
                                                }
                                            }
                                        }
                                        Text(content: tr! { "zh-Hans" => "可选功能", "en" => "Optional Features" })
                                    }
                                }
                                Column(padding_x: 16) { Divider }
                                NavLink(id: settings_plugins, route: SettingsRoute::Plugins) {
                                    Row(gap: if window.tv && !window.short { 18 } else { 12 }, align: center) {
                                        Column(width: if window.tv && !window.short { 36 } else { 22 }, align: center) {
                                            Stack(variant: quiet) {
                                                if window.tv && !window.short {
                                                    Label(title: tr! { "zh-Hans" => "插件", "en" => "Plugins" }, icon: "puzzlepiece.extension", display: icon, font_size: 26)
                                                } else {
                                                    Label(title: tr! { "zh-Hans" => "插件", "en" => "Plugins" }, icon: "puzzlepiece.extension", display: icon, font_size: 15)
                                                }
                                            }
                                        }
                                        Text(content: tr! { "zh-Hans" => "插件", "en" => "Plugins" })
                                    }
                                }
                                if app.web_ui_available {
                                    Column(padding_x: 16) { Divider }
                                    NavLink(id: settings_web_ui, route: SettingsRoute::WebUi) {
                                        Row(gap: if window.tv && !window.short { 18 } else { 12 }, align: center) {
                                            Column(width: if window.tv && !window.short { 36 } else { 22 }, align: center) {
                                                Stack(variant: quiet) {
                                                    if window.tv && !window.short {
                                                        Label(title: tr! { "zh-Hans" => "网页控制", "en" => "WebUI" }, icon: "globe", display: icon, font_size: 26)
                                                    } else {
                                                        Label(title: tr! { "zh-Hans" => "网页控制", "en" => "WebUI" }, icon: "globe", display: icon, font_size: 15)
                                                    }
                                                }
                                            }
                                            Text(content: tr! { "zh-Hans" => "网页控制", "en" => "WebUI" })
                                        }
                                    }
                                }
                                Column(padding_x: 16) { Divider }
                                NavLink(id: settings_runtime_logs, route: SettingsRoute::RuntimeLogs) {
                                    Row(gap: if window.tv && !window.short { 18 } else { 12 }, align: center) {
                                        Column(width: if window.tv && !window.short { 36 } else { 22 }, align: center) {
                                            Stack(variant: quiet) {
                                                if window.tv && !window.short {
                                                    Label(title: tr! { "zh-Hans" => "运行日志", "en" => "Runtime Logs" }, icon: "list.bullet.rectangle", display: icon, font_size: 26)
                                                } else {
                                                    Label(title: tr! { "zh-Hans" => "运行日志", "en" => "Runtime Logs" }, icon: "list.bullet.rectangle", display: icon, font_size: 15)
                                                }
                                            }
                                        }
                                        Text(content: tr! { "zh-Hans" => "运行日志", "en" => "Runtime Logs" })
                                    }
                                }
                            }
                        }
                        Stack(variant: card) {
                            settings_identity(app: app)
                        }
                    }
                }
                Destination |route| {
                    match route {
                        SettingsRoute::Playback => { playback_settings(app: app) }
                        SettingsRoute::Lyrics => { lyrics_settings(app: app) }
                        SettingsRoute::DesktopLyrics => {
                            if !window.tv {
                                desktop_lyrics_settings(app: app)
                            }
                        }
                        SettingsRoute::LocalMusic => {
                            if !window.tv {
                                local_music_settings(app: app)
                            }
                        }
                        SettingsRoute::Appearance => { appearance_settings(app: app) }
                        SettingsRoute::Fonts => {
                            if !window.tv {
                                fonts_settings(app: app, active: active)
                            }
                        }
                        SettingsRoute::MiniWindow => { mini_window_settings(app: app) }
                        SettingsRoute::Keys => {
                            if window.keyboard && !window.tv {
                                keys_settings(app: app)
                            }
                        }
                        SettingsRoute::Features => { optional_settings(app: app) }
                        SettingsRoute::Plugins => { plugins_settings(app: app, active: active) }
                        SettingsRoute::WebUi => { web_ui_settings(app: app) }
                        SettingsRoute::RuntimeLogs => { runtime_logs_settings(app: app) }
                    }
                }
                }
                Watch(value: draft.settings_path) => draft.fonts_filter_open.set(false)
                Watch(value: draft.settings_path) => draft.fonts_filter.set("")
                Watch(value: draft.settings_path) => draft.plugins_filter_open.set(false)
                Watch(value: draft.settings_path) => draft.plugins_filter.set("")
            }
        }
    }
}

#[component]
pub fn settings_identity(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 0) {
            Row(gap: 14, padding: 16, align: center) {
                Image(source: "assets/mark.png", width: 42, height: 42, label: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" })
                Column(gap: 3, align: leading) {
                    Text(content: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" }, style: headline)
                    Text(content: tr! { "zh-Hans" => "版本 {version}", "en" => "Version {version}"; version: window.app_version }, style: caption, emphasis: secondary)
                    if app.bern_credit {
                        if app.bern_link_supported {
                            Button(id: open_bern_homepage, label: tr! { "zh-Hans" => "使用Bern框架荣誉构建", "en" => "Proudly built with Bern" }, cursor: pointer) {
                                Text(content: tr! { "zh-Hans" => "使用Bern框架荣誉构建", "en" => "Proudly built with Bern" }, style: caption, emphasis: tertiary)
                            } => app.open_bern_homepage()
                        } else {
                            Text(content: tr! { "zh-Hans" => "使用Bern框架荣誉构建", "en" => "Proudly built with Bern" }, style: caption, emphasis: tertiary)
                        }
                    }
                }
                Spacer
            }
            Column(padding_x: 16) { Divider }
            if app.update_checking {
                Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                    Progress(label: tr! { "zh-Hans" => "正在检查更新…", "en" => "Checking for Updates…" })
                    Spacer
                }
            } else if app.update_available {
                Button(id: open_update_modal, label: tr! { "zh-Hans" => "发现新版本 v{version}", "en" => "Update Available v{version}"; version: app.update_version }, variant: row, width: fill) {
                    Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                        Column(width: 22, align: center) {
                            Label(title: tr! { "zh-Hans" => "发现新版本", "en" => "Update Available" }, icon: "arrow.down.circle", display: icon, font_size: 15)
                        }
                        Text(content: tr! { "zh-Hans" => "发现新版本 v{version}", "en" => "Update Available v{version}"; version: app.update_version }, bold: true)
                        Spacer
                        if app.update_stage == "downloading" {
                            Text(content: app.update_progress_text, style: caption, emphasis: secondary)
                        }
                        Stack(variant: quiet) {
                            Label(title: tr! { "zh-Hans" => "查看更新", "en" => "View Update" }, icon: "chevron.right", display: icon, font_size: 13)
                        }
                    }
                } => app.open_update_modal()
            } else {
                Button(id: check_update, label: tr! { "zh-Hans" => "检查更新", "en" => "Check for Updates" }, variant: row, width: fill) {
                    Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                        Column(width: 22, align: center) {
                            Stack(variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "检查更新", "en" => "Check for Updates" }, icon: "arrow.clockwise", display: icon, font_size: 15)
                            }
                        }
                        Text(content: tr! { "zh-Hans" => "检查更新", "en" => "Check for Updates" })
                        Spacer
                    }
                } => app.check_update()
            }
            if !window.watch {
                Column(padding_x: 16) { Divider }
                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                    Column(width: 22, align: center) {
                        Stack(variant: quiet) {
                            Label(title: tr! { "zh-Hans" => "自动检查更新", "en" => "Check Automatically" }, icon: "arrow.triangle.2.circlepath", display: icon, font_size: 15)
                        }
                    }
                    Text(content: tr! { "zh-Hans" => "自动检查更新", "en" => "Check Automatically" })
                    Spacer
                    Switch(id: auto_check_updates, label: tr! { "zh-Hans" => "自动检查更新", "en" => "Check Automatically" }, label_hidden: true, checked: app.auto_check_updates, style: switch) => app.set_auto_check_updates(app.auto_check_updates)
                }
            }
            if app.github_link_supported && !window.watch {
                Column(padding_x: 16) { Divider }
                Button(id: open_github_repo, label: tr! { "zh-Hans" => "GitHub", "en" => "GitHub" }, variant: row, width: fill) {
                    Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                        Column(width: 22, align: center) {
                            Stack(variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "GitHub", "en" => "GitHub" }, icon: "globe", display: icon, font_size: 15)
                            }
                        }
                        Text(content: tr! { "zh-Hans" => "GitHub", "en" => "GitHub" })
                        Spacer
                        Stack(variant: quiet) {
                            Label(title: tr! { "zh-Hans" => "打开", "en" => "Open" }, icon: "arrow.up.right.square", display: icon, font_size: 13)
                        }
                    }
                } => app.open_github_repo()
            }
            if app.external_ai_available && !window.watch {
                Column(padding_x: 16) { Divider }
                Button(id: copy_external_ai_prompt, label: tr! { "zh-Hans" => "对接外部 AI", "en" => "External AI" }, variant: row, width: fill) {
                    Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                        Column(width: 22, align: center) {
                            Stack(variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "对接外部 AI", "en" => "External AI" }, icon: "sparkles", display: icon, font_size: 15)
                            }
                        }
                        Text(content: tr! { "zh-Hans" => "对接外部 AI", "en" => "External AI" })
                        Spacer
                        Stack(variant: quiet) {
                            Label(title: tr! { "zh-Hans" => "复制", "en" => "Copy" }, icon: "square.on.square", display: icon, font_size: 13)
                        }
                    }
                } => app.copy_external_ai_prompt()
            }
        }
    }
}

#[component]
pub fn settings_account_entry(app: enji::Client) -> impl View {
    ui! {
        if app.login == Login::In {
            Button(id: open_account, label: tr! { "zh-Hans" => "个人资料：{name}", "en" => "Profile: {name}"; name: app.nickname }, variant: row, width: fill) {
                Row(gap: 14, padding: 16, align: center) {
                    Image(source: app.avatar, width: 52, height: 52, fit: cover, corner: 26)
                    Column(gap: 2, align: leading) {
                        Text(content: app.nickname, style: title3, bold: true, lines: 1)
                        Text(content: tr! { "zh-Hans" => "网易云音乐", "en" => "NetEase Cloud Music" }, style: caption, emphasis: secondary, lines: 1)
                    }
                    Spacer
                    Stack(variant: quiet) {
                        Label(title: tr! { "zh-Hans" => "个人资料", "en" => "Profile" }, icon: "chevron.right", display: icon, font_size: 13)
                    }
                }
            } => app.open_account()
        } else {
            Row(gap: 14, padding: if window.tv && !window.short { 24 } else { 16 }, align: center) {
                Image(source: "assets/mark.png", width: if window.tv && !window.short { 56 } else { 44 }, height: if window.tv && !window.short { 56 } else { 44 }, label: tr! { "zh-Hans" => "Enji Music", "en" => "Enji Music" })
                Text(content: tr! { "zh-Hans" => "未登录", "en" => "Not Signed In" }, style: headline)
                Spacer
                if window.tv {
                    Button(id: tv_settings_sign_in, label: tr! { "zh-Hans" => "扫码登录", "en" => "Sign In" }, icon: "qrcode", prominence: prominent, shape: capsule, height: if window.short { 42 } else { 58 }) => app.sign_in()
                } else {
                    Button(id: settings_sign_in, label: tr! { "zh-Hans" => "扫码登录", "en" => "Sign In" }, icon: "qrcode", prominence: prominent, shape: capsule) => app.sign_in()
                }
            }
        }
    }
}

#[component]
pub fn desktop_lyric_type(app: enji::Client) -> impl View {
    ui! {
        if !window.tv && !window.watch {
            Section {
                Column(gap: 4) {
                    Text(content: tr! { "zh-Hans" => "主行字号：{size}", "en" => "Primary text size: {size}"; size: app.desktop_style.primary_size })
                    Slider(id: desktop_primary_size, label: tr! { "zh-Hans" => "主行字号", "en" => "Primary text size" }, label_hidden: true, continuous: true, current: app.desktop_style.primary_size, min: 10, max: 72, step: 1) => app.set_desktop_lyric_value(DesktopLyricValue::PrimarySize, app.desktop_style.primary_size)
                }
                ColorPicker(id: desktop_primary_color, label: tr! { "zh-Hans" => "主行颜色", "en" => "Primary color" }, current: app.desktop_style.primary_rgb) => app.set_desktop_lyric_color(true, app.desktop_style.primary_rgb)
                Column(gap: 4) {
                    Text(content: tr! { "zh-Hans" => "副行字号：{size}", "en" => "Secondary text size: {size}"; size: app.desktop_style.secondary_size })
                    Slider(id: desktop_secondary_size, label: tr! { "zh-Hans" => "副行字号", "en" => "Secondary text size" }, label_hidden: true, continuous: true, current: app.desktop_style.secondary_size, min: 10, max: 72, step: 1) => app.set_desktop_lyric_value(DesktopLyricValue::SecondarySize, app.desktop_style.secondary_size)
                }
                ColorPicker(id: desktop_secondary_color, label: tr! { "zh-Hans" => "副行颜色", "en" => "Secondary color" }, current: app.desktop_style.secondary_rgb) => app.set_desktop_lyric_color(false, app.desktop_style.secondary_rgb)
                Column(gap: 4) {
                    Text(content: tr! { "zh-Hans" => "整体不透明度：{value}%", "en" => "Overall opacity: {value}%"; value: app.desktop_style.opacity })
                    Slider(id: desktop_opacity, label: tr! { "zh-Hans" => "整体不透明度", "en" => "Overall opacity" }, label_hidden: true, continuous: true, current: app.desktop_style.opacity, min: 0, max: 100, step: 1) => app.set_desktop_lyric_value(DesktopLyricValue::Opacity, app.desktop_style.opacity)
                }
                Picker(id: desktop_lyric_effect, label: tr! { "zh-Hans" => "文字效果", "en" => "Text Effect" }, selected: app.desktop_style.effect, style: menu) => app.set_desktop_lyric_effect(app.desktop_style.effect)
            }
        }
    }
}

#[component]
pub fn desktop_lyrics_settings(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:desktop_lyrics") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Text(content: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" }, style: large_title)
                if app.desktop_lyrics_supported {
                    Stack(variant: card) {
                        Column(gap: 0) {
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "显示桌面歌词", "en" => "Show Desktop Lyrics" }, icon: "captions.bubble", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "显示桌面歌词", "en" => "Show Desktop Lyrics" })
                                Spacer
                                Switch(id: desktop_lyrics, label: tr! { "zh-Hans" => "显示桌面歌词", "en" => "Show Desktop Lyrics" }, label_hidden: true, checked: app.desktop_lyrics, style: switch) => app.set_desktop_lyrics(app.desktop_lyrics)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "锁定桌面歌词", "en" => "Lock Desktop Lyrics" }, icon: "lock", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "锁定桌面歌词", "en" => "Lock Desktop Lyrics" })
                                Spacer
                                Switch(id: desktop_lyrics_locked, label: tr! { "zh-Hans" => "锁定桌面歌词", "en" => "Lock Desktop Lyrics" }, label_hidden: true, checked: app.desktop_lyrics_locked, style: switch) => app.set_desktop_lyrics_locked(app.desktop_lyrics_locked)
                            }
                        }
                    }
                }
                if !window.tv && !window.watch && app.desktop_style_supported {
                    Stack(variant: card) {
                        Column(gap: 0) {
                            Column(gap: 6, padding_x: 16, padding_y: 12) {
                                Text(content: tr! { "zh-Hans" => "主行字号：{size}", "en" => "Primary text size: {size}"; size: app.desktop_style.primary_size })
                                Slider(id: desktop_primary_size, label: tr! { "zh-Hans" => "主行字号", "en" => "Primary text size" }, label_hidden: true, continuous: true, current: app.desktop_style.primary_size, min: 10, max: 72, step: 1) => app.set_desktop_lyric_value(DesktopLyricValue::PrimarySize, app.desktop_style.primary_size)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Text(content: tr! { "zh-Hans" => "主行颜色", "en" => "Primary color" })
                                Spacer
                                ColorPicker(id: desktop_primary_color, label: tr! { "zh-Hans" => "主行颜色", "en" => "Primary color" }, label_hidden: true, current: app.desktop_style.primary_rgb) => app.set_desktop_lyric_color(true, app.desktop_style.primary_rgb)
                            }
                            Column(padding_x: 16) { Divider }
                            Column(gap: 6, padding_x: 16, padding_y: 12) {
                                Text(content: tr! { "zh-Hans" => "副行字号：{size}", "en" => "Secondary text size: {size}"; size: app.desktop_style.secondary_size })
                                Slider(id: desktop_secondary_size, label: tr! { "zh-Hans" => "副行字号", "en" => "Secondary text size" }, label_hidden: true, continuous: true, current: app.desktop_style.secondary_size, min: 10, max: 72, step: 1) => app.set_desktop_lyric_value(DesktopLyricValue::SecondarySize, app.desktop_style.secondary_size)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Text(content: tr! { "zh-Hans" => "副行颜色", "en" => "Secondary color" })
                                Spacer
                                ColorPicker(id: desktop_secondary_color, label: tr! { "zh-Hans" => "副行颜色", "en" => "Secondary color" }, label_hidden: true, current: app.desktop_style.secondary_rgb) => app.set_desktop_lyric_color(false, app.desktop_style.secondary_rgb)
                            }
                            Column(padding_x: 16) { Divider }
                            Column(gap: 6, padding_x: 16, padding_y: 12) {
                                Text(content: tr! { "zh-Hans" => "整体不透明度：{value}%", "en" => "Overall opacity: {value}%"; value: app.desktop_style.opacity })
                                Slider(id: desktop_opacity, label: tr! { "zh-Hans" => "整体不透明度", "en" => "Overall opacity" }, label_hidden: true, continuous: true, current: app.desktop_style.opacity, min: 0, max: 100, step: 1) => app.set_desktop_lyric_value(DesktopLyricValue::Opacity, app.desktop_style.opacity)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Text(content: tr! { "zh-Hans" => "文字效果", "en" => "Text Effect" })
                                Spacer
                                Picker(id: desktop_lyric_effect, label: tr! { "zh-Hans" => "文字效果", "en" => "Text Effect" }, label_hidden: true, selected: app.desktop_style.effect, style: menu) => app.set_desktop_lyric_effect(app.desktop_style.effect)
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn desktop_lyrics_window(app: enji::Client) -> impl View {
    ui! {
        Stack(reduce_motion: app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
            Form {
                desktop_lyric_type(app: app)
            }
        }
    }
}

#[component]
pub fn plugins_settings(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        Stack {
            ScrollView(restore_key: "settings:plugins") {
                Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                    Row(gap: 12, align: center) {
                        Text(content: tr! { "zh-Hans" => "插件", "en" => "Plugins" }, style: large_title)
                        Spacer
                        if !window.tv && !window.watch && !draft.plugins_filter_open {
                            IconButton(id: open_plugins_settings_filter, icon: "magnifyingglass", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "筛选插件", "en" => "Filter Plugins" }) => draft.plugins_filter_open.set(true)
                        }
                        if !window.tv && !window.watch {
                            Button(id: import_plugin, label: tr! { "zh-Hans" => "导入插件…", "en" => "Import Plugin…" }, icon: "plus", shape: capsule, pick: draft.plugin_file, files: ".enj") => app.import_plugin(draft.plugin_file)
                        }
                        Button(id: refresh_plugin_market, label: tr! { "zh-Hans" => "刷新插件目录", "en" => "Refresh Catalog" }, icon: "arrow.clockwise", shape: capsule, enabled: !app.offers_loading) => app.load_offers()
                    }
                    if !window.tv && !window.watch && draft.plugins_filter_open {
                        Row(gap: 8, align: center) {
                            Search(id: plugins_settings_filter_input, value: draft.plugins_filter, prompt: tr! { "zh-Hans" => "筛选插件", "en" => "Filter plugins" }, height: 36, font_size: 14, auto_focus: true)
                            IconButton(id: close_plugins_settings_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.plugins_filter_open.set(false)
                        }
                    }
                    if draft.plugins_filter == "" {
                        if app.has_plugins {
                            Column(gap: 8) {
                                Column(padding_x: 16) {
                                    Text(content: tr! { "zh-Hans" => "已安装", "en" => "Installed" }, style: footnote, bold: true, emphasis: secondary)
                                }
                                Stack(variant: card) {
                                    Column(gap: 0) {
                                        ForEach(items: app.plugins, key: id) |plugin| {
                                            plugin_settings_card_row(app: app, plugin: plugin)
                                        }
                                    }
                                }
                            }
                        }
                        Column(gap: 8) {
                            Column(padding_x: 16) {
                                Text(content: tr! { "zh-Hans" => "插件商店", "en" => "Plugin Market" }, style: footnote, bold: true, emphasis: secondary)
                            }
                            Stack(variant: card) {
                                Column(gap: 0) {
                                    ForEach(items: app.offers, key: id, skeleton: app.offers_loading, skeleton_count: 4) |offer| {
                                        offer_settings_card_row(app: app, offer: offer)
                                    }
                                }
                            }
                        }
                    } else {
                        Query(id: plugins_settings_filter_query, query: app.filter_plugins(draft.plugins_filter)) |res| {
                            Column(gap: 12) {
                                Row(padding_x: 4, align: center) {
                                    Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                    Spacer
                                }
                                if res.matched > 0 {
                                    Stack(variant: card) {
                                        Column(gap: 0) {
                                            ForEach(items: res.plugins, key: id) |plugin| {
                                                plugin_settings_card_row(app: app, plugin: plugin)
                                            }
                                            ForEach(items: res.offers, key: id) |offer| {
                                                offer_settings_card_row(app: app, offer: offer)
                                            }
                                        }
                                    }
                                } else {
                                    Row {
                                        Spacer
                                        Column(gap: 10, padding_y: 40, align: center) {
                                            Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                            Button(id: clear_plugins_settings_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.plugins_filter.set("")
                                        }
                                        Spacer
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Watch(value: true) => app.load_offers()
            if !window.tv && !window.watch {
                Shortcut(key: "cmd+f", enabled: active && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.plugins_filter_open.set(true)
                Shortcut(key: "escape", enabled: active && draft.plugins_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.plugins_filter_open.set(false)
            }
            if !draft.plugins_filter_open {
                Watch(value: true) => draft.plugins_filter.set("")
            }
        }
    }
}

#[component]
pub fn plugin_settings_card_row(app: enji::Client, plugin: enji::Plugin) -> impl View {
    ui! {
        Column(gap: 0, align: leading) {
            Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                Column(gap: 3, align: leading) {
                    Text(content: tr! { "zh-Hans" => "{name} {version}", "en" => "{name} {version}"; name: plugin.name, version: plugin.version }, bold: true)
                    Text(content: plugin.description, style: caption, emphasis: secondary, lines: 2)
                    plugin_permissions(playback: plugin.playback_control, gain: plugin.audio_gain)
                    if !plugin.fits {
                        Text(content: tr! { "zh-Hans" => "仅支持 {platforms}", "en" => "{platforms} only"; platforms: plugin.platforms }, style: caption, emphasis: tertiary)
                    }
                }
                Spacer
                Switch(id: plugin_enabled, label: plugin.name, label_hidden: true, checked: plugin.enabled, style: switch) => app.set_plugin_enabled(plugin.id, plugin.enabled)
                IconButton(id: remove_plugin, icon: "trash", font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "删除插件", "en" => "Remove Plugin" }) => app.remove_plugin(plugin.id)
            }
            if plugin.fits {
                Column(padding_x: 16, padding_y: 4) {
                    plugin_settings(app: app, plugin: plugin)
                }
            }
            Column(padding_x: 16) { Divider }
        }
    }
}

#[component]
pub fn offer_settings_card_row(app: enji::Client, offer: enji::Offer) -> impl View {
    ui! {
        Column(gap: 0) {
            Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                Column(gap: 3, align: leading) {
                    Text(content: tr! { "zh-Hans" => "{name} {version}", "en" => "{name} {version}"; name: offer.name, version: offer.version }, bold: true)
                    Text(content: offer.description, style: caption, emphasis: secondary, lines: 2)
                    plugin_permissions(playback: offer.playback_control, gain: offer.audio_gain)
                    if !offer.fits {
                        Text(content: tr! { "zh-Hans" => "仅支持 {platforms}", "en" => "{platforms} only"; platforms: offer.platforms }, style: caption, emphasis: tertiary)
                    }
                }
                Spacer
                if offer.installed && !offer.newer {
                    Text(content: tr! { "zh-Hans" => "已安装", "en" => "Installed" }, style: caption, emphasis: secondary)
                } else if offer.newer {
                    Button(id: update_plugin, label: tr! { "zh-Hans" => "更新", "en" => "Update" }, shape: capsule) => app.install_plugin(offer.id)
                } else {
                    Button(id: install_plugin, label: tr! { "zh-Hans" => "安装", "en" => "Install" }, shape: capsule, prominence: prominent) => app.install_plugin(offer.id)
                }
            }
            Column(padding_x: 16) { Divider }
        }
    }
}

#[component]
pub fn optional_settings(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:features") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Text(content: tr! { "zh-Hans" => "可选功能", "en" => "Optional Features" }, style: large_title)
                Stack(variant: card) {
                    Column(gap: 0) {
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "网易云音乐", "en" => "NetEase Cloud Music" }, icon: "music.note.list", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "网易云音乐", "en" => "NetEase Cloud Music" })
                            Spacer
                            Switch(id: netease, label: tr! { "zh-Hans" => "网易云音乐", "en" => "NetEase Cloud Music" }, label_hidden: true, checked: app.netease, style: switch) => app.set_netease(app.netease)
                        }
                        if app.netease {
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" }, icon: "heart", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" })
                                Spacer
                                Switch(id: heart_mode, label: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" }, label_hidden: true, checked: app.heart_mode, style: switch) => app.set_heart_mode(app.heart_mode)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "一起听", "en" => "Listen Together" }, icon: "headphones", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "一起听", "en" => "Listen Together" })
                                Spacer
                                Switch(id: together, label: tr! { "zh-Hans" => "一起听", "en" => "Listen Together" }, label_hidden: true, checked: app.together, style: switch) => app.set_together(app.together)
                            }
                            if !window.tv {
                                Column(padding_x: 16) { Divider }
                                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                    Column(width: 22, align: center) {
                                        Stack(variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "年度听歌报告", "en" => "Annual Report" }, icon: "calendar", display: icon, font_size: 15)
                                        }
                                    }
                                    Text(content: tr! { "zh-Hans" => "年度听歌报告", "en" => "Annual Report" })
                                    Spacer
                                    Switch(id: annual_report, label: tr! { "zh-Hans" => "年度听歌报告", "en" => "Annual Report" }, label_hidden: true, checked: app.annual_report, style: switch) => app.set_annual_report(app.annual_report)
                                }
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "评论区", "en" => "Comments" }, icon: "text.bubble", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "评论区", "en" => "Comments" })
                                Spacer
                                Switch(id: comments_enabled, label: tr! { "zh-Hans" => "评论区", "en" => "Comments" }, label_hidden: true, checked: app.comments_enabled, style: switch) => app.set_comments_enabled(app.comments_enabled)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" }, icon: "info.circle", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" })
                                Spacer
                                Switch(id: details_enabled, label: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" }, label_hidden: true, checked: app.details_enabled, style: switch) => app.set_details_enabled(app.details_enabled)
                            }
                        }
                        Slot(id: feature_switches)
                    }
                }
                Stack(variant: card) {
                    Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                        Column(width: 22, align: center) {
                            Stack(variant: quiet) {
                                Label(title: tr! { "zh-Hans" => "显示 Bern 框架署名", "en" => "Show Bern Credit" }, icon: "sparkles", display: icon, font_size: 15)
                            }
                        }
                        Text(content: tr! { "zh-Hans" => "显示 Bern 框架署名", "en" => "Show Bern Credit" })
                        Spacer
                        Switch(id: bern_credit, label: tr! { "zh-Hans" => "显示 Bern 框架署名", "en" => "Show Bern Credit" }, label_hidden: true, checked: app.bern_credit, style: switch) => app.set_bern_credit(app.bern_credit)
                    }
                }
            }
        }
    }
}

#[component]
pub fn playback_settings(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Stack {
            ScrollView(restore_key: "settings:playback") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Text(content: tr! { "zh-Hans" => "播放与音频", "en" => "Playback & Audio" }, style: large_title)
                Stack(variant: card) {
                    Column(gap: 0) {
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "音质", "en" => "Quality" }, icon: "waveform", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "音质", "en" => "Quality" })
                            Spacer
                            Picker(id: quality, label: tr! { "zh-Hans" => "音质", "en" => "Quality" }, label_hidden: true, selected: app.quality, style: menu) => app.set_quality(app.quality)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "定时关闭", "en" => "Sleep Timer" }, icon: "moon", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "定时关闭", "en" => "Sleep Timer" })
                            Spacer
                            if app.sleep_timer_active {
                                Stack(variant: tint) {
                                    if app.sleep_timer_end_of_track {
                                        Text(content: tr! { "zh-Hans" => "播完当前歌曲", "en" => "End of Track" }, style: subheadline, lines: 1)
                                    } else {
                                        Text(content: app.sleep_timer_countdown, style: subheadline, bold: true, lines: 1)
                                    }
                                }
                            } else {
                                Text(content: tr! { "zh-Hans" => "关闭", "en" => "Off" }, emphasis: secondary, lines: 1)
                            }
                            PopoverButton(
                                id: settings_sleep_timer,
                                presented: draft.sleep_timer_settings_open,
                                label: tr! { "zh-Hans" => "定时关闭", "en" => "Sleep Timer" },
                                icon: "chevron.up.chevron.down",
                                height: 28,
                                font_size: 13,
                                prominence: plain,
                            ) {
                                sleep_timer_popover(app: app)
                            }
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "编码与比特率", "en" => "Codec and Bitrate" }, icon: "info.circle", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "编码与比特率", "en" => "Codec and Bitrate" })
                            Spacer
                            Switch(id: show_format, label: tr! { "zh-Hans" => "编码与比特率", "en" => "Codec and Bitrate" }, label_hidden: true, checked: app.show_format, style: switch) => app.set_show_format(app.show_format)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "播放次数", "en" => "Play Counts" }, icon: "chart.bar", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "播放次数", "en" => "Play Counts" })
                            Spacer
                            Switch(id: play_counts, label: tr! { "zh-Hans" => "播放次数", "en" => "Play Counts" }, label_hidden: true, checked: app.show_plays, style: switch) => app.set_show_plays(app.show_plays)
                        }
                    }
                }
                Stack(variant: card) {
                    loudness_settings(app: app)
                }
                if app.usb_available {
                    Column(gap: 8) {
                        Stack(variant: card) {
                            Column(gap: 0) {
                                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                    Column(width: 22, align: center) {
                                        Stack(variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "USB 独占输出", "en" => "USB Exclusive Output" }, icon: "hifispeaker", display: icon, font_size: 15)
                                        }
                                    }
                                    Text(content: tr! { "zh-Hans" => "USB 独占输出", "en" => "USB Exclusive Output" })
                                    Spacer
                                    Switch(id: usb_exclusive, label: tr! { "zh-Hans" => "USB 独占输出", "en" => "USB Exclusive Output" }, label_hidden: true, checked: app.usb_exclusive, style: switch) => app.set_usb_exclusive(app.usb_exclusive)
                                }
                                if app.usb_exclusive {
                                    Column(padding_x: 16, padding_y: 8) {
                                        if app.usb_format != "" {
                                            Text(content: app.usb_format, style: caption, emphasis: secondary)
                                        } else if app.usb_refused {
                                            Text(content: tr! { "zh-Hans" => "这台设备无法独占播放这首歌", "en" => "This device can't play this song exclusively" }, style: caption, emphasis: secondary)
                                        } else if !app.usb_plugged {
                                            Text(content: tr! { "zh-Hans" => "未连接 USB 音频设备", "en" => "No USB audio device" }, style: caption, emphasis: secondary)
                                        }
                                    }
                                }
                            }
                        }
                        Column(padding_x: 16) {
                            Text(content: tr! { "zh-Hans" => "启用独占输出时，系统音量不再生效，请先调低设备音量。", "en" => "In exclusive mode, system volume no longer applies. Turn down the device volume first." }, style: caption, emphasis: secondary)
                        }
                    }
                }
                if app.netease {
                    Stack(variant: card) {
                        Column(gap: 0) {
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "同步听歌记录", "en" => "Sync Listening" }, icon: "clock.arrow.circlepath", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "同步听歌记录", "en" => "Sync Listening" })
                                Spacer
                                Switch(id: report_listening, label: tr! { "zh-Hans" => "同步听歌记录", "en" => "Sync Listening" }, label_hidden: true, checked: app.report_listening, style: switch) => app.set_report_listening(app.report_listening)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "启动时打开私人漫游", "en" => "Start with Roaming" }, icon: "dot.radiowaves.left.and.right", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "启动时打开私人漫游", "en" => "Start with Roaming" })
                                Spacer
                                Switch(id: fm_on_start, label: tr! { "zh-Hans" => "启动时打开私人漫游", "en" => "Start with Roaming" }, label_hidden: true, checked: app.fm_on_start, style: switch) => app.set_fm_on_start(app.fm_on_start)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "海外 IP 播放", "en" => "Overseas IP Playback" }, icon: "globe", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "海外 IP 播放", "en" => "Overseas IP Playback" })
                                Spacer
                                Switch(id: real_ip_enabled, label: tr! { "zh-Hans" => "海外 IP 播放", "en" => "Overseas IP Playback" }, label_hidden: true, checked: app.real_ip_enabled, style: switch) => app.set_real_ip_enabled(app.real_ip_enabled)
                            }
                            if app.real_ip_enabled && !window.tv {
                                Column(padding_x: 16) { Divider }
                                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                    Column(width: 22, align: center) {
                                        Stack(variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "国内 IP", "en" => "China IP" }, icon: "server.rack", display: icon, font_size: 15)
                                        }
                                    }
                                    Text(content: tr! { "zh-Hans" => "国内 IP", "en" => "China IP" })
                                    Spacer
                                    Column(width: 160) {
                                        TextInput(id: real_ip, label: tr! { "zh-Hans" => "国内 IP", "en" => "China IP" }, label_hidden: true, value: draft.real_ip, prompt: tr! { "zh-Hans" => "留空自动随机", "en" => "Blank for random" }) => app.set_real_ip(draft.real_ip)
                                    }
                                    Button(id: apply_real_ip, label: tr! { "zh-Hans" => "应用", "en" => "Apply" }, shape: capsule) => app.set_real_ip(draft.real_ip)
                                }
                            }
                        }
                    }
                }
                if app.desktop {
                    Stack(variant: card) {
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "关闭窗口时", "en" => "When the Window Closes" }, icon: "xmark.circle", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "关闭窗口时", "en" => "When the Window Closes" })
                            Spacer
                            Picker(id: on_close, label: tr! { "zh-Hans" => "关闭窗口时", "en" => "When the Window Closes" }, label_hidden: true, selected: app.on_close, style: menu) => app.set_on_close(app.on_close)
                        }
                    }
                }
            }
            }
            Watch(value: app.real_ip) => draft.real_ip.set(app.real_ip)
        }
    }
}

#[component]
pub fn local_music_settings(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:local_music") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Watch(value: true) => app.ensure_local(true)
                Text(content: tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" }, style: large_title)
                if app.phone_folder == "" && !window.tv && !window.watch {
                    Flow(gap: 10) {
                        Button(id: settings_add_folder, label: tr! { "zh-Hans" => "添加文件夹", "en" => "Add Folder" }, icon: "plus", shape: capsule, pick: draft.folder, files: "folder") => app.add_folder(draft.folder)
                        if app.desktop || app.android {
                            Button(id: settings_auto_scan, label: tr! { "zh-Hans" => "扫描本机音乐", "en" => "Scan Device Music" }, icon: "magnifyingglass", shape: capsule) => app.auto_scan_local()
                        }
                        if app.has_folders {
                            Button(id: settings_rescan, label: tr! { "zh-Hans" => "重新扫描", "en" => "Scan Again" }, icon: "arrow.clockwise", shape: capsule) => app.rescan()
                        }
                    }
                }
                if app.phone_folder != "" {
                    Stack(variant: card) {
                        Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "「文件」App 中的 Enji", "en" => "Enji in the Files App" }, icon: "folder", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "「文件」App 中的 Enji", "en" => "Enji in the Files App" })
                            Spacer
                            Text(content: tr! { "zh-Hans" => "{count} 首", "en" => "{count} songs"; count: app.local_count }, emphasis: secondary)
                        }
                    }
                } else if app.has_folders {
                    Stack(variant: card) {
                        Column(gap: 0) {
                            ForEach(items: app.folders, key: key) |folder| {
                                Column(gap: 0) {
                                    Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                                        Column(width: 22, align: center) {
                                            Stack(variant: quiet) {
                                                Label(title: folder.name, icon: "folder", display: icon, font_size: 15)
                                            }
                                        }
                                        Column(gap: 2, align: leading) {
                                            Text(content: folder.name, lines: 1)
                                            if folder.path != "" {
                                                Text(content: folder.path, style: caption, emphasis: secondary, lines: 1)
                                            }
                                        }
                                        Spacer
                                        Text(content: tr! { "zh-Hans" => "{count} 首", "en" => "{count} songs"; count: folder.count }, emphasis: secondary)
                                        IconButton(id: remove_folder, icon: "xmark", prominence: plain, label: tr! { "zh-Hans" => "移除文件夹", "en" => "Remove Folder" }) => app.remove_folder(folder.key)
                                    }
                                    Column(padding_x: 16) { Divider }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn lyrics_settings(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:lyrics") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Text(content: tr! { "zh-Hans" => "歌词", "en" => "Lyrics" }, style: large_title)
                Stack(variant: card) {
                    Column(gap: 0) {
                        if !window.tv && !window.watch {
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "歌词字号", "en" => "Lyric Size" }, icon: "textformat.size", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "歌词字号", "en" => "Lyric Size" })
                                Spacer
                                if window.compact {
                                    Picker(id: settings_lyric_size_compact, label: tr! { "zh-Hans" => "歌词字号", "en" => "Lyric Size" }, label_hidden: true, selected: app.lyric_size, style: menu) => app.set_lyric_size(app.lyric_size)
                                } else {
                                    Picker(id: settings_lyric_size, label: tr! { "zh-Hans" => "歌词字号", "en" => "Lyric Size" }, label_hidden: true, selected: app.lyric_size, style: segmented) => app.set_lyric_size(app.lyric_size)
                                }
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "歌词对齐", "en" => "Lyric Alignment" }, icon: "textformat", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "歌词对齐", "en" => "Lyric Alignment" })
                                Spacer
                                Picker(id: settings_lyric_align, label: tr! { "zh-Hans" => "歌词对齐", "en" => "Lyric Alignment" }, label_hidden: true, selected: app.lyric_align, style: segmented) => app.set_lyric_align(app.lyric_align)
                            }
                            Column(padding_x: 16) { Divider }
                        }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "歌词翻译", "en" => "Lyric Translations" }, icon: "globe", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "歌词翻译", "en" => "Lyric Translations" })
                            Spacer
                            Switch(id: translation, label: tr! { "zh-Hans" => "歌词翻译", "en" => "Lyric Translations" }, label_hidden: true, checked: app.show_translation, style: switch) => app.set_show_translation(app.show_translation)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "假名注音", "en" => "Furigana" }, icon: "character.phonetic", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "假名注音", "en" => "Furigana" })
                            Spacer
                            Switch(id: furigana, label: tr! { "zh-Hans" => "假名注音", "en" => "Furigana" }, label_hidden: true, checked: app.show_furigana, style: switch) => app.set_show_furigana(app.show_furigana)
                        }
                        if app.phone && !window.tv {
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "封面下的歌词", "en" => "Lyrics Under the Cover" }, icon: "quote.bubble", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "封面下的歌词", "en" => "Lyrics Under the Cover" })
                                Spacer
                                Switch(id: cover_lyrics, label: tr! { "zh-Hans" => "封面下的歌词", "en" => "Lyrics Under the Cover" }, label_hidden: true, checked: app.cover_lyrics, style: switch) => app.set_cover_lyrics(app.cover_lyrics)
                            }
                        }
                    }
                }
                if app.netease {
                    Stack(variant: card) {
                        Column(gap: 0) {
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "在线歌词与封面", "en" => "Online Lyrics and Covers" }, icon: "quote.bubble", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "在线歌词与封面", "en" => "Online Lyrics and Covers" })
                                Spacer
                                Switch(id: online_info, label: tr! { "zh-Hans" => "在线歌词与封面", "en" => "Online Lyrics and Covers" }, label_hidden: true, checked: app.online_info, style: switch) => app.set_online_info(app.online_info)
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "逐字歌词", "en" => "Word-by-Word Lyrics" }, icon: "text.bubble", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "逐字歌词", "en" => "Word-by-Word Lyrics" })
                                Spacer
                                Switch(id: word_lyrics, label: tr! { "zh-Hans" => "逐字歌词", "en" => "Word-by-Word Lyrics" }, label_hidden: true, checked: app.word_lyrics, style: switch) => app.set_word_lyrics(app.word_lyrics)
                            }
                        }
                    }
                }
                if app.windows {
                    Stack(variant: card) {
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "音响歌词", "en" => "Speaker Lyrics" }, icon: "speaker.wave.2", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "音响歌词", "en" => "Speaker Lyrics" })
                            Spacer
                            Switch(id: speaker_lyrics, label: tr! { "zh-Hans" => "音响歌词", "en" => "Speaker Lyrics" }, label_hidden: true, checked: app.speaker_lyrics, style: switch) => app.set_speaker_lyrics(app.speaker_lyrics)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn appearance_settings(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:appearance") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Text(content: tr! { "zh-Hans" => "外观与语言", "en" => "Appearance & Language" }, style: large_title)
                Stack(variant: card) {
                    Column(gap: 0) {
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "外观", "en" => "Appearance" }, icon: "paintpalette", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "外观", "en" => "Appearance" })
                            Spacer
                            Picker(id: appearance, label: tr! { "zh-Hans" => "外观", "en" => "Appearance" }, label_hidden: true, selected: app.appearance, style: segmented) => app.set_appearance(app.appearance)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "封面背景", "en" => "Cover Backdrop" }, icon: "photo", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "封面背景", "en" => "Cover Backdrop" })
                            Spacer
                            Switch(id: backdrop, label: tr! { "zh-Hans" => "封面背景", "en" => "Cover Backdrop" }, label_hidden: true, checked: app.backdrop, style: switch) => app.set_backdrop(app.backdrop)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "封面光效", "en" => "Cover Glow" }, icon: "sparkles", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "封面光效", "en" => "Cover Glow" })
                            Spacer
                            Switch(id: cover_glow, label: tr! { "zh-Hans" => "封面光效", "en" => "Cover Glow" }, label_hidden: true, checked: app.cover_glow, style: switch) => app.set_cover_glow(app.cover_glow)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "低性能模式", "en" => "Low performance mode" }, icon: "speedometer", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "低性能模式", "en" => "Low performance mode" })
                            Spacer
                            Switch(id: low_power, label: tr! { "zh-Hans" => "低性能模式", "en" => "Low performance mode" }, label_hidden: true, checked: app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram), style: switch) => app.set_low_power(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram))
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "语言", "en" => "Language" }, icon: "globe", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "语言", "en" => "Language" })
                            Spacer
                            LanguagePicker(id: language, label: tr! { "zh-Hans" => "语言", "en" => "Language" }, label_hidden: true)
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn fonts_settings(app: enji::Client, active: bool, #[session] draft: MainDraft) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:fonts") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Watch(value: true) => app.ensure_fonts()
                Row(gap: 12, align: center) {
                    Text(content: tr! { "zh-Hans" => "字体", "en" => "Fonts" }, style: large_title)
                    Spacer
                    if !window.tv && !window.watch && !draft.fonts_filter_open {
                        IconButton(id: open_fonts_filter, icon: "magnifyingglass", height: 32, font_size: 15, prominence: plain, label: tr! { "zh-Hans" => "筛选字体", "en" => "Filter Fonts" }) => draft.fonts_filter_open.set(true)
                    }
                }
                if !window.tv && !window.watch && draft.fonts_filter_open {
                    Row(gap: 8, align: center) {
                        Search(id: fonts_filter_input, value: draft.fonts_filter, prompt: tr! { "zh-Hans" => "筛选字体", "en" => "Filter fonts" }, height: 36, font_size: 14, auto_focus: true)
                        IconButton(id: close_fonts_filter, icon: "xmark", height: 32, font_size: 14, prominence: plain, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.fonts_filter_open.set(false)
                    }
                }
                Stack(variant: card) {
                    Column(gap: 0) {
                        if window.compact {
                            Column(gap: 8, padding_x: 16, padding_y: 12) {
                                Row(gap: 12, align: center) {
                                    Column(width: 22, align: center) {
                                        Stack(variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "界面字体", "en" => "Interface Font" }, icon: "textformat", display: icon, font_size: 15)
                                        }
                                    }
                                    Text(content: tr! { "zh-Hans" => "界面字体", "en" => "Interface Font" })
                                }
                                Picker(id: ui_font_compact, label: tr! { "zh-Hans" => "界面字体", "en" => "Interface Font" }, label_hidden: true, selected: app.ui_font, items: app.font_options, key: family, item_label: label, style: combobox, prompt: tr! { "zh-Hans" => "搜索字体", "en" => "Search Fonts" }) => app.set_ui_font(app.ui_font)
                            }
                            Column(padding_x: 16) { Divider }
                            Column(gap: 8, padding_x: 16, padding_y: 12) {
                                Row(gap: 12, align: center) {
                                    Column(width: 22, align: center) {
                                        Stack(variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "歌词字体", "en" => "Lyrics Font" }, icon: "quote.bubble", display: icon, font_size: 15)
                                        }
                                    }
                                    Text(content: tr! { "zh-Hans" => "歌词字体", "en" => "Lyrics Font" })
                                }
                                Picker(id: lyric_font_compact, label: tr! { "zh-Hans" => "歌词字体", "en" => "Lyrics Font" }, label_hidden: true, selected: app.lyric_font, items: app.font_options, key: family, item_label: label, style: combobox, prompt: tr! { "zh-Hans" => "搜索字体", "en" => "Search Fonts" }) => app.set_lyric_font(app.lyric_font)
                            }
                            Column(padding_x: 16) { Divider }
                            Column(gap: 8, padding_x: 16, padding_y: 12) {
                                Row(gap: 12, align: center) {
                                    Column(width: 22, align: center) {
                                        Stack(variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "歌曲与作者字体", "en" => "Track & Artist Font" }, icon: "music.note", display: icon, font_size: 15)
                                        }
                                    }
                                    Text(content: tr! { "zh-Hans" => "歌曲与作者字体", "en" => "Track & Artist Font" })
                                }
                                Picker(id: track_font_compact, label: tr! { "zh-Hans" => "歌曲与作者字体", "en" => "Track & Artist Font" }, label_hidden: true, selected: app.track_font, items: app.font_options, key: family, item_label: label, style: combobox, prompt: tr! { "zh-Hans" => "搜索字体", "en" => "Search Fonts" }) => app.set_track_font(app.track_font)
                            }
                        } else {
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "界面字体", "en" => "Interface Font" }, icon: "textformat", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "界面字体", "en" => "Interface Font" })
                                Spacer
                                Column(width: 240) {
                                    Picker(id: ui_font, label: tr! { "zh-Hans" => "界面字体", "en" => "Interface Font" }, label_hidden: true, selected: app.ui_font, items: app.font_options, key: family, item_label: label, style: combobox, prompt: tr! { "zh-Hans" => "搜索字体", "en" => "Search Fonts" }) => app.set_ui_font(app.ui_font)
                                }
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "歌词字体", "en" => "Lyrics Font" }, icon: "quote.bubble", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "歌词字体", "en" => "Lyrics Font" })
                                Spacer
                                Column(width: 240) {
                                    Picker(id: lyric_font, label: tr! { "zh-Hans" => "歌词字体", "en" => "Lyrics Font" }, label_hidden: true, selected: app.lyric_font, items: app.font_options, key: family, item_label: label, style: combobox, prompt: tr! { "zh-Hans" => "搜索字体", "en" => "Search Fonts" }) => app.set_lyric_font(app.lyric_font)
                                }
                            }
                            Column(padding_x: 16) { Divider }
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "歌曲与作者字体", "en" => "Track & Artist Font" }, icon: "music.note", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "歌曲与作者字体", "en" => "Track & Artist Font" })
                                Spacer
                                Column(width: 240) {
                                    Picker(id: track_font, label: tr! { "zh-Hans" => "歌曲与作者字体", "en" => "Track & Artist Font" }, label_hidden: true, selected: app.track_font, items: app.font_options, key: family, item_label: label, style: combobox, prompt: tr! { "zh-Hans" => "搜索字体", "en" => "Search Fonts" }) => app.set_track_font(app.track_font)
                                }
                            }
                        }
                    }
                }
                if draft.fonts_filter == "" {
                    Stack(variant: card) {
                        Column(gap: 0) {
                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                Column(width: 22, align: center) {
                                    Stack(variant: quiet) {
                                        Label(title: tr! { "zh-Hans" => "自定义字体", "en" => "Custom Fonts" }, icon: "doc", display: icon, font_size: 15)
                                    }
                                }
                                Text(content: tr! { "zh-Hans" => "自定义字体", "en" => "Custom Fonts" })
                                Spacer
                                Button(id: import_font, label: tr! { "zh-Hans" => "导入字体…", "en" => "Import Font…" }, icon: "plus", shape: capsule, pick: draft.font_file, files: ".ttf .otf .ttc") => app.import_font(draft.font_file)
                            }
                            if app.has_custom_fonts {
                                ForEach(items: app.custom_fonts, key: file) |font| {
                                    custom_font_row(app: app, font: font)
                                }
                            }
                        }
                    }
                } else {
                    Query(id: fonts_filter_query, query: app.filter_fonts(draft.fonts_filter)) |res| {
                        Column(gap: 12) {
                            Row(padding_x: 4, align: center) {
                                Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, style: caption, emphasis: secondary)
                                Spacer
                            }
                            if res.matched > 0 {
                                Stack(variant: card) {
                                    Column(gap: 0) {
                                        ForEach(items: res.custom_fonts, key: file) |font| {
                                            custom_font_row(app: app, font: font)
                                        }
                                        ForEach(items: res.font_options, key: family) |opt| {
                                            filtered_font_option_row(app: app, opt: opt)
                                        }
                                    }
                                }
                            } else {
                                Row {
                                    Spacer
                                    Column(gap: 10, padding_y: 36, align: center) {
                                        Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, style: subheadline, emphasis: secondary)
                                        Button(id: clear_fonts_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 32) => draft.fonts_filter.set("")
                                    }
                                    Spacer
                                }
                            }
                        }
                    }
                }
                if !window.tv && !window.watch {
                    Shortcut(key: "cmd+f", enabled: active && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.fonts_filter_open.set(true)
                    Shortcut(key: "escape", enabled: active && draft.fonts_filter_open && !draft.now && !draft.bar_queue_open && !draft.now_queue_open && !app.plugins_open) => draft.fonts_filter_open.set(false)
                }
                if !draft.fonts_filter_open {
                    Watch(value: true) => draft.fonts_filter.set("")
                }
            }
        }
    }
}

#[component]
pub fn custom_font_row(app: enji::Client, font: enji::CustomFont) -> impl View {
    ui! {
        Column(gap: 0) {
            Column(padding_x: 16) { Divider }
            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                Text(content: font.family, font_family: font.family, lines: 1)
                Spacer
                IconButton(id: remove_custom_font, icon: "trash", prominence: plain, label: tr! { "zh-Hans" => "删除", "en" => "Remove" }) => app.remove_custom_font(font.file)
            }
        }
    }
}

#[component]
pub fn filtered_font_option_row(app: enji::Client, opt: enji::FontOption) -> impl View {
    ui! {
        Column(gap: 0) {
            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                Text(content: opt.label, font_family: opt.family, lines: 1)
                Spacer
                Menu(id: apply_filtered_font, label: tr! { "zh-Hans" => "应用字体", "en" => "Apply Font" }, icon: "ellipsis", style: icon) {
                    MenuItem(id: set_filtered_ui_font, label: tr! { "zh-Hans" => "设为界面字体", "en" => "Use for Interface" }, icon: "textformat") => app.set_ui_font(opt.family)
                    MenuItem(id: set_filtered_lyric_font, label: tr! { "zh-Hans" => "设为歌词字体", "en" => "Use for Lyrics" }, icon: "quote.bubble") => app.set_lyric_font(opt.family)
                    MenuItem(id: set_filtered_track_font, label: tr! { "zh-Hans" => "设为歌曲与作者字体", "en" => "Use for Track & Artist" }, icon: "music.note") => app.set_track_font(opt.family)
                }
            }
            Column(padding_x: 16) { Divider }
        }
    }
}

#[component]
pub fn web_ui_settings(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Stack {
            ScrollView(restore_key: "settings:web_ui") {
                    Column(gap: 20, padding_x: if window.tv { if window.short { 40 } else { 80 } } else if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                        Text(content: tr! { "zh-Hans" => "网页控制", "en" => "WebUI" }, style: large_title)
                        Stack(variant: card) {
                            Column(gap: 0) {
                                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                    Column(width: 22, align: center) {
                                        Stack(variant: quiet) {
                                            Label(title: tr! { "zh-Hans" => "网页控制", "en" => "WebUI" }, icon: "globe", display: icon, font_size: 15)
                                        }
                                    }
                                    Text(content: tr! { "zh-Hans" => "网页控制", "en" => "WebUI" })
                                    Spacer
                                    Switch(id: web_ui_enabled, label: tr! { "zh-Hans" => "网页控制", "en" => "WebUI" }, label_hidden: true, checked: app.web_ui_enabled, style: switch) => app.set_web_ui_enabled(app.web_ui_enabled)
                                }
                                if !window.tv {
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                        Column(width: 22, align: center) {
                                            Stack(variant: quiet) {
                                                Label(title: tr! { "zh-Hans" => "端口", "en" => "Port" }, icon: "server.rack", display: icon, font_size: 15)
                                            }
                                        }
                                        Text(content: tr! { "zh-Hans" => "端口", "en" => "Port" })
                                        Spacer
                                        Column(width: 100) {
                                            TextInput(id: web_ui_port, label: tr! { "zh-Hans" => "端口", "en" => "Port" }, label_hidden: true, value: draft.web_ui_port, prompt: tr! { "zh-Hans" => "8787", "en" => "8787" }) => app.set_web_ui_port(draft.web_ui_port)
                                        }
                                        Button(id: apply_web_ui_port, label: tr! { "zh-Hans" => "应用", "en" => "Apply" }, shape: capsule) => app.set_web_ui_port(draft.web_ui_port)
                                    }
                                }
                            }
                        }
                        if app.web_ui_enabled && (app.web_ui_error != "" || app.web_ui_running) {
                            Stack(variant: card) {
                                Column(gap: 0) {
                                    if app.web_ui_error != "" {
                                        Row(gap: 12, padding_x: 16, padding_y: 12, align: center) {
                                            Text(content: app.web_ui_error, style: footnote, color: status.error, lines: 2)
                                        }
                                    } else if app.web_ui_running {
                                        if window.tv && app.web_ui_qr.url != "" {
                                            Row(gap: 20, padding_x: 20, padding_y: 16, align: center) {
                                                Stack(variant: qr, appearance: light) {
                                                    Column(padding: 10) {
                                                        Image(source: app.web_ui_qr, width: if window.short { 128 } else { 180 }, height: if window.short { 128 } else { 180 }, label: tr! { "zh-Hans" => "网页控制二维码", "en" => "WebUI QR Code" })
                                                    }
                                                }
                                                Column(gap: 6, align: leading) {
                                                    Text(content: tr! { "zh-Hans" => "局域网", "en" => "LAN" }, style: headline, bold: true)
                                                    if app.web_ui_lan_url != "" {
                                                        Text(content: app.web_ui_lan_url, style: callout, emphasis: secondary, lines: 1)
                                                    } else {
                                                        Text(content: app.web_ui_local_url, style: callout, emphasis: secondary, lines: 1)
                                                    }
                                                }
                                                Spacer
                                            }
                                        } else {
                                            Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                                Column(width: 22, align: center) {
                                                    Stack(variant: quiet) {
                                                        Label(title: tr! { "zh-Hans" => "本机", "en" => "Local" }, icon: "house", display: icon, font_size: 15)
                                                    }
                                                }
                                                Column(gap: 2, align: leading) {
                                                    Text(content: tr! { "zh-Hans" => "本机", "en" => "Local" })
                                                    Text(content: app.web_ui_local_url, style: caption, emphasis: secondary, lines: 1)
                                                }
                                                Spacer
                                                if app.web_ui_can_open {
                                                    Button(id: open_web_ui, label: tr! { "zh-Hans" => "打开", "en" => "Open" }, icon: "arrow.up.right.square", shape: capsule, prominence: prominent) => app.open_web_ui()
                                                }
                                                Button(id: copy_web_ui_local, label: tr! { "zh-Hans" => "复制", "en" => "Copy" }, icon: "square.on.square", shape: capsule) => app.copy_web_ui_url(app.web_ui_local_url)
                                            }
                                            if app.web_ui_lan_url != "" {
                                                Column(padding_x: 16) { Divider }
                                                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                                    Column(width: 22, align: center) {
                                                        Stack(variant: quiet) {
                                                            Label(title: tr! { "zh-Hans" => "局域网", "en" => "LAN" }, icon: "wifi", display: icon, font_size: 15)
                                                        }
                                                    }
                                                    Column(gap: 2, align: leading) {
                                                        Text(content: tr! { "zh-Hans" => "局域网", "en" => "LAN" })
                                                        Text(content: app.web_ui_lan_url, style: caption, emphasis: secondary, lines: 1)
                                                    }
                                                    Spacer
                                                    Button(id: copy_web_ui_lan, label: tr! { "zh-Hans" => "复制", "en" => "Copy" }, icon: "square.on.square", shape: capsule) => app.copy_web_ui_url(app.web_ui_lan_url)
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
            }
            Watch(value: app.web_ui_port) => draft.web_ui_port.set(app.web_ui_port)
        }
    }
}

#[component]
pub fn keys_settings(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:keys") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Text(content: tr! { "zh-Hans" => "快捷键", "en" => "Keyboard Shortcuts" }, style: large_title)
                Stack(variant: card) {
                    Column(gap: 0) {
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "播放 / 暂停", "en" => "Play / Pause" })
                            Spacer
                            if app.keys.play_pause != app.default_keys.play_pause {
                                IconButton(id: key_play_pause_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::PlayPause)
                            }
                            ShortcutInput(id: key_play_pause, label: tr! { "zh-Hans" => "播放 / 暂停", "en" => "Play / Pause" }, label_hidden: true, current: app.keys.play_pause) => app.set_shortcut(KeyAction::PlayPause, app.keys.play_pause)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "上一首", "en" => "Previous" })
                            Spacer
                            if app.keys.previous_song != app.default_keys.previous_song {
                                IconButton(id: key_previous_song_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::PreviousSong)
                            }
                            ShortcutInput(id: key_previous_song, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }, label_hidden: true, current: app.keys.previous_song) => app.set_shortcut(KeyAction::PreviousSong, app.keys.previous_song)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "下一首", "en" => "Next" })
                            Spacer
                            if app.keys.next_song != app.default_keys.next_song {
                                IconButton(id: key_next_song_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::NextSong)
                            }
                            ShortcutInput(id: key_next_song, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }, label_hidden: true, current: app.keys.next_song) => app.set_shortcut(KeyAction::NextSong, app.keys.next_song)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "提高音量", "en" => "Volume Up" })
                            Spacer
                            if app.keys.volume_up != app.default_keys.volume_up {
                                IconButton(id: key_volume_up_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::VolumeUp)
                            }
                            ShortcutInput(id: key_volume_up, label: tr! { "zh-Hans" => "提高音量", "en" => "Volume Up" }, label_hidden: true, current: app.keys.volume_up) => app.set_shortcut(KeyAction::VolumeUp, app.keys.volume_up)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "降低音量", "en" => "Volume Down" })
                            Spacer
                            if app.keys.volume_down != app.default_keys.volume_down {
                                IconButton(id: key_volume_down_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::VolumeDown)
                            }
                            ShortcutInput(id: key_volume_down, label: tr! { "zh-Hans" => "降低音量", "en" => "Volume Down" }, label_hidden: true, current: app.keys.volume_down) => app.set_shortcut(KeyAction::VolumeDown, app.keys.volume_down)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "静音", "en" => "Mute" })
                            Spacer
                            if app.keys.mute != app.default_keys.mute {
                                IconButton(id: key_mute_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::Mute)
                            }
                            ShortcutInput(id: key_mute, label: tr! { "zh-Hans" => "静音", "en" => "Mute" }, label_hidden: true, current: app.keys.mute) => app.set_shortcut(KeyAction::Mute, app.keys.mute)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "切换播放方式", "en" => "Next Play Mode" })
                            Spacer
                            if app.keys.next_mode != app.default_keys.next_mode {
                                IconButton(id: key_next_mode_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::NextMode)
                            }
                            ShortcutInput(id: key_next_mode, label: tr! { "zh-Hans" => "切换播放方式", "en" => "Next Play Mode" }, label_hidden: true, current: app.keys.next_mode) => app.set_shortcut(KeyAction::NextMode, app.keys.next_mode)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "喜欢 / 取消喜欢", "en" => "Like / Unlike" })
                            Spacer
                            if app.keys.toggle_like != app.default_keys.toggle_like {
                                IconButton(id: key_toggle_like_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::ToggleLike)
                            }
                            ShortcutInput(id: key_toggle_like, label: tr! { "zh-Hans" => "喜欢 / 取消喜欢", "en" => "Like / Unlike" }, label_hidden: true, current: app.keys.toggle_like) => app.set_shortcut(KeyAction::ToggleLike, app.keys.toggle_like)
                        }
                    }
                }
                Stack(variant: card) {
                    Column(gap: 0) {
                        if app.desktop_lyrics_supported {
                            Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                Text(content: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" })
                                Spacer
                                if app.keys.desktop_lyrics != app.default_keys.desktop_lyrics {
                                    IconButton(id: key_desktop_lyrics_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::DesktopLyrics)
                                }
                                ShortcutInput(id: key_desktop_lyrics, label: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" }, label_hidden: true, current: app.keys.desktop_lyrics) => app.set_shortcut(KeyAction::DesktopLyrics, app.keys.desktop_lyrics)
                            }
                        }
                        if app.mini_window_supported {
                            if app.desktop_lyrics_supported {
                                Column(padding_x: 16) { Divider }
                            }
                            Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                Text(content: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" })
                                Spacer
                                if app.keys.mini_window != app.default_keys.mini_window {
                                    IconButton(id: key_mini_window_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::MiniWindow)
                                }
                                ShortcutInput(id: key_mini_window, label: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" }, label_hidden: true, current: app.keys.mini_window) => app.set_shortcut(KeyAction::MiniWindow, app.keys.mini_window)
                            }
                        }
                        if app.desktop_lyrics_supported || app.mini_window_supported {
                            Column(padding_x: 16) { Divider }
                        }
                        if app.default_keys.open_settings != "" {
                            Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                Text(content: tr! { "zh-Hans" => "打开设置", "en" => "Open Settings" })
                                Spacer
                                if app.keys.open_settings != app.default_keys.open_settings {
                                    IconButton(id: key_open_settings_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::OpenSettings)
                                }
                                ShortcutInput(id: key_open_settings, label: tr! { "zh-Hans" => "打开设置", "en" => "Open Settings" }, label_hidden: true, current: app.keys.open_settings) => app.set_shortcut(KeyAction::OpenSettings, app.keys.open_settings)
                            }
                            Column(padding_x: 16) { Divider }
                        }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "增大歌词字号", "en" => "Larger Lyrics" })
                            Spacer
                            if app.keys.lyric_larger != app.default_keys.lyric_larger {
                                IconButton(id: key_lyric_larger_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::LyricLarger)
                            }
                            ShortcutInput(id: key_lyric_larger, label: tr! { "zh-Hans" => "增大歌词字号", "en" => "Larger Lyrics" }, label_hidden: true, current: app.keys.lyric_larger) => app.set_shortcut(KeyAction::LyricLarger, app.keys.lyric_larger)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "减小歌词字号", "en" => "Smaller Lyrics" })
                            Spacer
                            if app.keys.lyric_smaller != app.default_keys.lyric_smaller {
                                IconButton(id: key_lyric_smaller_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::LyricSmaller)
                            }
                            ShortcutInput(id: key_lyric_smaller, label: tr! { "zh-Hans" => "减小歌词字号", "en" => "Smaller Lyrics" }, label_hidden: true, current: app.keys.lyric_smaller) => app.set_shortcut(KeyAction::LyricSmaller, app.keys.lyric_smaller)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                            Text(content: tr! { "zh-Hans" => "标准歌词字号", "en" => "Standard Lyric Size" })
                            Spacer
                            if app.keys.lyric_reset != app.default_keys.lyric_reset {
                                IconButton(id: key_lyric_reset_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_shortcut(KeyAction::LyricReset)
                            }
                            ShortcutInput(id: key_lyric_reset, label: tr! { "zh-Hans" => "标准歌词字号", "en" => "Standard Lyric Size" }, label_hidden: true, current: app.keys.lyric_reset) => app.set_shortcut(KeyAction::LyricReset, app.keys.lyric_reset)
                        }
                    }
                }
                Row(gap: 12, padding_x: 4, align: center) {
                    Text(
                        content: tr! {
                            "zh-Hans" => "点按快捷键，再按下新的组合键；Esc 取消，⌫ 清除。",
                            "en" => "Click a shortcut, then press the new keys; Esc cancels, Delete clears."
                        },
                        style: caption,
                        emphasis: secondary,
                    )
                    Spacer
                    Button(
                        id: keys_defaults,
                        label: tr! { "zh-Hans" => "全部恢复默认", "en" => "Restore All Defaults" },
                        enabled: app.keys_changed,
                    ) => app.reset_shortcuts()
                }
                if app.global_shortcuts_supported {
                    Column(gap: 12) {
                        Text(content: tr! { "zh-Hans" => "全局快捷键", "en" => "Global Shortcuts" }, style: title2)
                        Stack(variant: card) {
                            Column(gap: 0) {
                                Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                                    Text(content: tr! { "zh-Hans" => "启用全局快捷键", "en" => "Enable Global Shortcuts" })
                                    Spacer
                                    Switch(
                                        id: global_shortcuts_enabled,
                                        label: tr! { "zh-Hans" => "启用全局快捷键", "en" => "Enable Global Shortcuts" },
                                        label_hidden: true,
                                        checked: app.global_shortcuts_enabled,
                                        style: switch,
                                    ) => app.set_global_shortcuts_enabled(app.global_shortcuts_enabled)
                                }
                            }
                        }
                        if app.global_shortcuts_enabled {
                            Stack(variant: card) {
                                Column(gap: 0) {
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "播放 / 暂停", "en" => "Play / Pause" })
                                        Spacer
                                        if app.global_keys.play_pause != app.default_global_keys.play_pause {
                                            IconButton(id: global_key_play_pause_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::PlayPause)
                                        }
                                        ShortcutInput(id: global_key_play_pause, label: tr! { "zh-Hans" => "全局播放 / 暂停", "en" => "Global Play / Pause" }, label_hidden: true, current: app.global_keys.play_pause) => app.set_global_shortcut(GlobalKeyAction::PlayPause, app.global_keys.play_pause)
                                    }
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "上一首", "en" => "Previous" })
                                        Spacer
                                        if app.global_keys.previous_song != app.default_global_keys.previous_song {
                                            IconButton(id: global_key_previous_song_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::PreviousSong)
                                        }
                                        ShortcutInput(id: global_key_previous_song, label: tr! { "zh-Hans" => "全局上一首", "en" => "Global Previous" }, label_hidden: true, current: app.global_keys.previous_song) => app.set_global_shortcut(GlobalKeyAction::PreviousSong, app.global_keys.previous_song)
                                    }
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "下一首", "en" => "Next" })
                                        Spacer
                                        if app.global_keys.next_song != app.default_global_keys.next_song {
                                            IconButton(id: global_key_next_song_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::NextSong)
                                        }
                                        ShortcutInput(id: global_key_next_song, label: tr! { "zh-Hans" => "全局下一首", "en" => "Global Next" }, label_hidden: true, current: app.global_keys.next_song) => app.set_global_shortcut(GlobalKeyAction::NextSong, app.global_keys.next_song)
                                    }
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "提高音量", "en" => "Volume Up" })
                                        Spacer
                                        if app.global_keys.volume_up != app.default_global_keys.volume_up {
                                            IconButton(id: global_key_volume_up_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::VolumeUp)
                                        }
                                        ShortcutInput(id: global_key_volume_up, label: tr! { "zh-Hans" => "全局提高音量", "en" => "Global Volume Up" }, label_hidden: true, current: app.global_keys.volume_up) => app.set_global_shortcut(GlobalKeyAction::VolumeUp, app.global_keys.volume_up)
                                    }
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "降低音量", "en" => "Volume Down" })
                                        Spacer
                                        if app.global_keys.volume_down != app.default_global_keys.volume_down {
                                            IconButton(id: global_key_volume_down_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::VolumeDown)
                                        }
                                        ShortcutInput(id: global_key_volume_down, label: tr! { "zh-Hans" => "全局降低音量", "en" => "Global Volume Down" }, label_hidden: true, current: app.global_keys.volume_down) => app.set_global_shortcut(GlobalKeyAction::VolumeDown, app.global_keys.volume_down)
                                    }
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "静音", "en" => "Mute" })
                                        Spacer
                                        if app.global_keys.mute != app.default_global_keys.mute {
                                            IconButton(id: global_key_mute_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::Mute)
                                        }
                                        ShortcutInput(id: global_key_mute, label: tr! { "zh-Hans" => "全局静音", "en" => "Global Mute" }, label_hidden: true, current: app.global_keys.mute) => app.set_global_shortcut(GlobalKeyAction::Mute, app.global_keys.mute)
                                    }
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "切换播放方式", "en" => "Next Play Mode" })
                                        Spacer
                                        if app.global_keys.next_mode != app.default_global_keys.next_mode {
                                            IconButton(id: global_key_next_mode_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::NextMode)
                                        }
                                        ShortcutInput(id: global_key_next_mode, label: tr! { "zh-Hans" => "全局切换播放方式", "en" => "Global Next Play Mode" }, label_hidden: true, current: app.global_keys.next_mode) => app.set_global_shortcut(GlobalKeyAction::NextMode, app.global_keys.next_mode)
                                    }
                                    Column(padding_x: 16) { Divider }
                                    Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                        Text(content: tr! { "zh-Hans" => "喜欢 / 取消喜欢", "en" => "Like / Unlike" })
                                        Spacer
                                        if app.global_keys.toggle_like != app.default_global_keys.toggle_like {
                                            IconButton(id: global_key_toggle_like_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::ToggleLike)
                                        }
                                        ShortcutInput(id: global_key_toggle_like, label: tr! { "zh-Hans" => "全局喜欢 / 取消喜欢", "en" => "Global Like / Unlike" }, label_hidden: true, current: app.global_keys.toggle_like) => app.set_global_shortcut(GlobalKeyAction::ToggleLike, app.global_keys.toggle_like)
                                    }
                                    if app.desktop_lyrics_supported {
                                        Column(padding_x: 16) { Divider }
                                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                            Text(content: tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" })
                                            Spacer
                                            if app.global_keys.desktop_lyrics != app.default_global_keys.desktop_lyrics {
                                                IconButton(id: global_key_desktop_lyrics_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::DesktopLyrics)
                                            }
                                            ShortcutInput(id: global_key_desktop_lyrics, label: tr! { "zh-Hans" => "全局桌面歌词", "en" => "Global Desktop Lyrics" }, label_hidden: true, current: app.global_keys.desktop_lyrics) => app.set_global_shortcut(GlobalKeyAction::DesktopLyrics, app.global_keys.desktop_lyrics)
                                        }
                                    }
                                    if app.mini_window_supported {
                                        Column(padding_x: 16) { Divider }
                                        Row(gap: 8, padding_x: 16, padding_y: 10, align: center) {
                                            Text(content: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" })
                                            Spacer
                                            if app.global_keys.mini_window != app.default_global_keys.mini_window {
                                                IconButton(id: global_key_mini_window_default, icon: "arrow.triangle.2.circlepath", label: tr! { "zh-Hans" => "恢复默认", "en" => "Restore Default" }, prominence: plain) => app.reset_global_shortcut(GlobalKeyAction::MiniWindow)
                                            }
                                            ShortcutInput(id: global_key_mini_window, label: tr! { "zh-Hans" => "全局 Mini 窗口", "en" => "Global Mini Window" }, label_hidden: true, current: app.global_keys.mini_window) => app.set_global_shortcut(GlobalKeyAction::MiniWindow, app.global_keys.mini_window)
                                        }
                                    }
                                }
                            }
                            Row(gap: 12, padding_x: 4, align: center) {
                                Text(
                                    content: tr! {
                                        "zh-Hans" => "非前台时也可触发，需包含修饰键；Esc 取消，⌫ 清除。",
                                        "en" => "Works in the background; requires a modifier key. Esc cancels, Delete clears."
                                    },
                                    style: caption,
                                    emphasis: secondary,
                                )
                                Spacer
                                Button(
                                    id: global_keys_defaults,
                                    label: tr! { "zh-Hans" => "全部恢复默认", "en" => "Restore All Defaults" },
                                    enabled: app.global_keys_changed,
                                ) => app.reset_global_shortcuts()
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn runtime_logs_settings(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Column(gap: 0) {
            Column(gap: 12, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 20 }) {
                if window.compact {
                    Column(gap: 10, align: leading) {
                        Text(content: tr! { "zh-Hans" => "运行日志", "en" => "Runtime Logs" }, style: large_title)
                        Flow(gap: 8) {
                            if !window.tv && !window.watch {
                                Button(
                                    id: copy_runtime_logs_compact,
                                    label: tr! { "zh-Hans" => "复制", "en" => "Copy" },
                                    icon: "square.on.square",
                                    shape: capsule
                                ) => app.copy_runtime_logs(app.runtime_log_level, draft.log_keyword, 500)
                                Button(
                                    id: export_runtime_logs_compact,
                                    label: tr! { "zh-Hans" => "导出", "en" => "Export" },
                                    icon: "square.and.arrow.up",
                                    shape: capsule,
                                    save: draft.log_export_path,
                                    suggested_name: tr! { "zh-Hans" => "enji-runtime.log", "en" => "enji-runtime.log" },
                                    files: ".log .txt"
                                ) => app.export_runtime_logs(draft.log_export_path, app.runtime_log_level, draft.log_keyword, 500)
                            }
                            Button(
                                id: clear_runtime_logs_compact,
                                label: tr! { "zh-Hans" => "清空", "en" => "Clear" },
                                icon: "trash",
                                shape: capsule,
                                role: destructive
                            ) => app.clear_runtime_logs()
                        }
                    }
                    TextInput(
                        id: runtime_log_keyword_compact,
                        label: tr! { "zh-Hans" => "筛选日志", "en" => "Filter Logs" },
                        label_hidden: true,
                        value: draft.log_keyword,
                        prompt: tr! { "zh-Hans" => "搜索模块或内容", "en" => "Filter target or message" }
                    )
                    Row(gap: 12, align: center) {
                        Picker(
                            id: runtime_log_level_compact,
                            label: tr! { "zh-Hans" => "级别", "en" => "Level" },
                            label_hidden: true,
                            selected: app.runtime_log_level,
                            style: menu
                        ) => app.set_runtime_log_level(app.runtime_log_level)
                        Spacer
                        Switch(
                            id: runtime_log_auto_scroll_compact,
                            label: tr! { "zh-Hans" => "自动滚动", "en" => "Auto-scroll" },
                            value: draft.log_auto_scroll,
                            style: switch
                        )
                    }
                } else {
                    Row(gap: 12, align: center) {
                        Text(content: tr! { "zh-Hans" => "运行日志", "en" => "Runtime Logs" }, style: large_title)
                        Spacer
                        if !window.tv && !window.watch {
                            Button(
                                id: copy_runtime_logs,
                                label: tr! { "zh-Hans" => "复制", "en" => "Copy" },
                                icon: "square.on.square",
                                shape: capsule
                            ) => app.copy_runtime_logs(app.runtime_log_level, draft.log_keyword, 500)
                            Button(
                                id: export_runtime_logs,
                                label: tr! { "zh-Hans" => "导出", "en" => "Export" },
                                icon: "square.and.arrow.up",
                                shape: capsule,
                                save: draft.log_export_path,
                                suggested_name: tr! { "zh-Hans" => "enji-runtime.log", "en" => "enji-runtime.log" },
                                files: ".log .txt"
                            ) => app.export_runtime_logs(draft.log_export_path, app.runtime_log_level, draft.log_keyword, 500)
                        }
                        Button(
                            id: clear_runtime_logs,
                            label: tr! { "zh-Hans" => "清空", "en" => "Clear" },
                            icon: "trash",
                            shape: capsule,
                            role: destructive
                        ) => app.clear_runtime_logs()
                    }
                    Row(gap: 12, align: center) {
                        Picker(
                            id: runtime_log_level,
                            label: tr! { "zh-Hans" => "级别", "en" => "Level" },
                            label_hidden: true,
                            selected: app.runtime_log_level,
                            style: menu
                        ) => app.set_runtime_log_level(app.runtime_log_level)
                        if !window.tv {
                            TextInput(
                                id: runtime_log_keyword,
                                label: tr! { "zh-Hans" => "筛选日志", "en" => "Filter Logs" },
                                label_hidden: true,
                                value: draft.log_keyword,
                                prompt: tr! { "zh-Hans" => "搜索模块或内容", "en" => "Filter target or message" }
                            )
                        }
                        Switch(
                            id: runtime_log_auto_scroll,
                            label: tr! { "zh-Hans" => "自动滚动", "en" => "Auto-scroll" },
                            value: draft.log_auto_scroll,
                            style: switch
                        )
                    }
                }
            }
            Divider
            Query(
                id: runtime_log_results,
                query: app.runtime_logs(app.runtime_log_level, draft.log_keyword, 500),
                loading: tr! { "zh-Hans" => "正在读取日志…", "en" => "Loading logs…" },
                failed: tr! { "zh-Hans" => "无法读取日志", "en" => "Failed to load logs" }
            ) |snapshot| {
                if snapshot.has_entries {
                    ScrollView(
                        open_at: 1,
                        scroll_to: snapshot.latest_seq,
                        scroll_key: if draft.log_auto_scroll { snapshot.latest_seq } else { 0 },
                        anchor: 1
                    ) {
                        Column(gap: 4, padding_x: if window.compact { 16 } else { 32 }, padding_y: 12, align: leading) {
                            if snapshot.dropped > 0 {
                                Text(
                                    content: tr! { "zh-Hans" => "已省略更早的 {count} 条日志", "en" => "{count} earlier entries omitted"; count: snapshot.dropped },
                                    style: caption,
                                    emphasis: tertiary
                                )
                            }
                            ForEach(items: snapshot.entries, key: seq) |entry| {
                                runtime_log_row(app: app, entry: entry)
                            }
                        }
                    }
                } else {
                    Column(padding_x: if window.compact { 16 } else { 32 }, padding_y: 36, align: center) {
                        Text(content: tr! { "zh-Hans" => "暂无日志", "en" => "No logs" }, emphasis: secondary)
                    }
                }
            }
        }
    }
}

#[component]
pub fn runtime_log_row(app: enji::Client, entry: RuntimeLogEntry) -> impl View {
    ui! {
        Column(gap: 4, padding_y: 6, align: leading) {
            Row(gap: 8, align: center) {
                match entry.level {
                    RuntimeLogLevel::Error => { Badge(content: entry.level_label, tone: error) }
                    RuntimeLogLevel::Warn => { Badge(content: entry.level_label, tone: warning) }
                    RuntimeLogLevel::Info => { Badge(content: entry.level_label, tone: accent) }
                    RuntimeLogLevel::Debug => { Badge(content: entry.level_label, tone: neutral) }
                    RuntimeLogLevel::Trace => { Badge(content: entry.level_label, tone: neutral) }
                }
                Text(content: entry.time, style: code, emphasis: tertiary, lines: 1, selectable: true)
                Text(content: entry.source, style: code, emphasis: tertiary, lines: 1, selectable: true)
                Text(content: entry.target, style: code, emphasis: secondary, lines: 1, selectable: true)
                Spacer
                if !window.tv && !window.watch {
                    IconButton(
                        id: copy_runtime_log_line,
                        icon: "square.on.square",
                        font_size: 12,
                        height: 24,
                        prominence: plain,
                        label: tr! { "zh-Hans" => "复制该条日志", "en" => "Copy Log Entry" }
                    ) => app.copy_runtime_log_line(entry.raw_line)
                }
            }
            match entry.level {
                RuntimeLogLevel::Error => {
                    Text(content: entry.message, style: code, color: status.error, selectable: true)
                }
                RuntimeLogLevel::Warn => {
                    Text(content: entry.message, style: code, color: status.warning, selectable: true)
                }
                RuntimeLogLevel::Info => {
                    Text(content: entry.message, style: code, emphasis: primary, selectable: true)
                }
                RuntimeLogLevel::Debug => {
                    Text(content: entry.message, style: code, emphasis: secondary, selectable: true)
                }
                RuntimeLogLevel::Trace => {
                    Text(content: entry.message, style: code, emphasis: secondary, selectable: true)
                }
            }
            Divider
        }
    }
}

#[component]
pub fn watch_runtime_logs(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        Column(gap: 6, variant: watch_page, align: leading) {
            Row(gap: 6, align: center) {
                IconButton(
                    id: watch_logs_back,
                    icon: "chevron.left",
                    prominence: plain,
                    label: tr! { "zh-Hans" => "返回设置", "en" => "Back to Settings" }
                ) => draft.watch_logs_open.set(false)
                Text(content: tr! { "zh-Hans" => "运行日志", "en" => "Runtime Logs" }, style: headline, bold: true, lines: 1)
                Spacer
                IconButton(
                    id: watch_clear_runtime_logs,
                    icon: "trash",
                    prominence: plain,
                    label: tr! { "zh-Hans" => "清空", "en" => "Clear" }
                ) => app.clear_runtime_logs()
            }
            Picker(
                id: watch_runtime_log_level,
                label: tr! { "zh-Hans" => "级别", "en" => "Level" },
                selected: app.runtime_log_level,
                style: menu
            ) => app.set_runtime_log_level(app.runtime_log_level)
            Switch(
                id: watch_runtime_log_auto_scroll,
                label: tr! { "zh-Hans" => "自动滚动", "en" => "Auto-scroll" },
                value: draft.log_auto_scroll,
                style: switch
            )
            Query(
                id: watch_runtime_log_results,
                query: app.runtime_logs(app.runtime_log_level, "", 120),
                loading: tr! { "zh-Hans" => "正在读取日志…", "en" => "Loading logs…" },
                failed: tr! { "zh-Hans" => "无法读取日志", "en" => "Failed to load logs" }
            ) |snapshot| {
                if snapshot.has_entries {
                    ScrollView(
                        open_at: 1,
                        scroll_to: snapshot.latest_seq,
                        scroll_key: if draft.log_auto_scroll { snapshot.latest_seq } else { 0 },
                        anchor: 1
                    ) {
                        Column(gap: 6, align: leading) {
                            ForEach(items: snapshot.entries, key: seq) |entry| {
                                Column(gap: 2, align: leading) {
                                    Row(gap: 4, align: center) {
                                        match entry.level {
                                            RuntimeLogLevel::Error => { Badge(content: entry.level_label, tone: error) }
                                            RuntimeLogLevel::Warn => { Badge(content: entry.level_label, tone: warning) }
                                            RuntimeLogLevel::Info => { Badge(content: entry.level_label, tone: accent) }
                                            RuntimeLogLevel::Debug => { Badge(content: entry.level_label, tone: neutral) }
                                            RuntimeLogLevel::Trace => { Badge(content: entry.level_label, tone: neutral) }
                                        }
                                        Text(content: entry.time, style: caption, emphasis: tertiary, lines: 1)
                                    }
                                    match entry.level {
                                        RuntimeLogLevel::Error => {
                                            Text(content: entry.message, style: code, color: status.error)
                                        }
                                        RuntimeLogLevel::Warn => {
                                            Text(content: entry.message, style: code, color: status.warning)
                                        }
                                        RuntimeLogLevel::Info => {
                                            Text(content: entry.message, style: code, emphasis: primary)
                                        }
                                        RuntimeLogLevel::Debug => {
                                            Text(content: entry.message, style: code, emphasis: secondary)
                                        }
                                        RuntimeLogLevel::Trace => {
                                            Text(content: entry.message, style: code, emphasis: secondary)
                                        }
                                    }
                                    Divider
                                }
                            }
                        }
                    }
                } else {
                    Text(content: tr! { "zh-Hans" => "暂无日志", "en" => "No logs" }, style: caption, emphasis: secondary)
                }
            }
        }
    }
}

#[component]
pub fn watch_settings_list(app: enji::Client, #[session] draft: MainDraft) -> impl View {
    ui! {
        if draft.watch_logs_open {
            watch_runtime_logs(app: app)
        } else {
        Form(gap: 8) {
            Text(content: tr! { "zh-Hans" => "设置", "en" => "Settings" }, style: headline, bold: true)
            if app.netease {
                if app.login == Login::In {
                    Button(id: open_account, label: app.nickname, icon: "person.crop.circle", width: fill) => app.open_account()
                } else {
                    Button(id: settings_sign_in, label: tr! { "zh-Hans" => "扫码登录", "en" => "Sign In" }, icon: "qrcode", prominence: prominent, width: fill) => app.sign_in()
                }
            }
            Switch(id: netease, label: tr! { "zh-Hans" => "网易云音乐", "en" => "NetEase Cloud Music" }, checked: app.netease, style: switch) => app.set_netease(app.netease)
            if app.netease {
                Switch(id: online_info, label: tr! { "zh-Hans" => "在线歌词与封面", "en" => "Online Lyrics and Covers" }, checked: app.online_info, style: switch) => app.set_online_info(app.online_info)
                Switch(id: word_lyrics, label: tr! { "zh-Hans" => "逐字歌词", "en" => "Word-by-Word Lyrics" }, checked: app.word_lyrics, style: switch) => app.set_word_lyrics(app.word_lyrics)
                Switch(id: heart_mode, label: tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" }, checked: app.heart_mode, style: switch) => app.set_heart_mode(app.heart_mode)
                Switch(id: together, label: tr! { "zh-Hans" => "一起听", "en" => "Listen Together" }, checked: app.together, style: switch) => app.set_together(app.together)
                Switch(id: comments_enabled, label: tr! { "zh-Hans" => "评论区", "en" => "Comments" }, checked: app.comments_enabled, style: switch) => app.set_comments_enabled(app.comments_enabled)
                Switch(id: details_enabled, label: tr! { "zh-Hans" => "歌曲介绍", "en" => "Song Information" }, checked: app.details_enabled, style: switch) => app.set_details_enabled(app.details_enabled)
                Switch(id: fm_on_start, label: tr! { "zh-Hans" => "启动时打开私人漫游", "en" => "Start with Roaming" }, checked: app.fm_on_start, style: switch) => app.set_fm_on_start(app.fm_on_start)
            }
            Slot(id: feature_switches)
            Switch(id: bern_credit, label: tr! { "zh-Hans" => "显示 Bern 框架署名", "en" => "Show Bern Credit" }, checked: app.bern_credit, style: switch) => app.set_bern_credit(app.bern_credit)
            Picker(id: quality, label: tr! { "zh-Hans" => "音质", "en" => "Quality" }, selected: app.quality, style: menu) => app.set_quality(app.quality)
            loudness_settings(app: app)
            Switch(id: translation, label: tr! { "zh-Hans" => "歌词翻译", "en" => "Lyric Translations" }, checked: app.show_translation, style: switch) => app.set_show_translation(app.show_translation)
            Switch(id: furigana, label: tr! { "zh-Hans" => "假名注音", "en" => "Furigana" }, checked: app.show_furigana, style: switch) => app.set_show_furigana(app.show_furigana)
            Switch(id: show_format, label: tr! { "zh-Hans" => "编码与比特率", "en" => "Codec and Bitrate" }, checked: app.show_format, style: switch) => app.set_show_format(app.show_format)
            Switch(id: play_counts, label: tr! { "zh-Hans" => "播放次数", "en" => "Play Counts" }, checked: app.show_plays, style: switch) => app.set_show_plays(app.show_plays)
            if app.netease {
                Switch(id: report_listening, label: tr! { "zh-Hans" => "同步听歌记录", "en" => "Sync Listening" }, checked: app.report_listening, style: switch) => app.set_report_listening(app.report_listening)
                Switch(id: real_ip_enabled, label: tr! { "zh-Hans" => "海外 IP 播放", "en" => "Overseas IP Playback" }, checked: app.real_ip_enabled, style: switch) => app.set_real_ip_enabled(app.real_ip_enabled)
            }
            Button(id: open_plugins, label: tr! { "zh-Hans" => "插件", "en" => "Plugins" }, icon: "puzzlepiece.extension", width: fill) => app.open_plugins()
            Button(id: watch_open_runtime_logs, label: tr! { "zh-Hans" => "运行日志", "en" => "Runtime Logs" }, icon: "list.bullet.rectangle", width: fill) => draft.watch_logs_open.set(true)
            Picker(id: appearance, label: tr! { "zh-Hans" => "外观", "en" => "Appearance" }, selected: app.appearance, style: menu) => app.set_appearance(app.appearance)
            Switch(id: low_power, label: tr! { "zh-Hans" => "低性能模式", "en" => "Low performance mode" }, checked: app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram), style: switch) => app.set_low_power(app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram))
            LanguagePicker(id: language, label: tr! { "zh-Hans" => "语言", "en" => "Language" })
            Text(content: tr! { "zh-Hans" => "版本 {version}", "en" => "Version {version}"; version: window.app_version }, style: caption, emphasis: secondary)
            if app.bern_credit {
                Text(content: tr! { "zh-Hans" => "使用Bern框架荣誉构建", "en" => "Proudly built with Bern" }, style: caption, emphasis: tertiary)
            }
            if app.update_checking {
                Progress(label: tr! { "zh-Hans" => "正在检查更新…", "en" => "Checking…" })
            } else if app.update_available {
                Button(id: watch_open_update, label: tr! { "zh-Hans" => "新版本 v{version}", "en" => "v{version} Available"; version: app.update_version }, icon: "arrow.down.circle", prominence: prominent, width: fill) => app.open_update_modal()
            } else {
                Button(id: watch_check_update, label: tr! { "zh-Hans" => "检查更新", "en" => "Check for Updates" }, icon: "arrow.clockwise", width: fill) => app.check_update()
            }
        }
        }
    }
}

// MARK: - Mini Window Settings & Floating Player

#[component]
pub fn mini_window_settings(app: enji::Client) -> impl View {
    ui! {
        ScrollView(restore_key: "settings:mini_window") {
            Column(gap: 20, padding_x: if window.compact { 16 } else { 32 }, padding_y: if window.compact { 12 } else { 24 }) {
                Text(content: tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" }, style: large_title)
                Stack(variant: card) {
                    Column(gap: 0) {
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "显示 Mini 窗口", "en" => "Show Mini Window" }, icon: "pip.enter", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "显示 Mini 窗口", "en" => "Show Mini Window" })
                            Spacer
                            Switch(id: mini_window_shown, label: tr! { "zh-Hans" => "显示 Mini 窗口", "en" => "Show Mini Window" }, label_hidden: true, checked: app.mini_window, style: switch) => app.set_mini_window(app.mini_window)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "毛玻璃背景", "en" => "Translucent Background" }, icon: "sparkles", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "毛玻璃背景", "en" => "Translucent Background" })
                            Spacer
                            Switch(id: mini_window_blur, label: tr! { "zh-Hans" => "毛玻璃背景", "en" => "Translucent Background" }, label_hidden: true, checked: app.mini_window_blur, style: switch) => app.set_mini_window_blur(app.mini_window_blur)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "贴边磁吸", "en" => "Snap to Edges" }, icon: "sidebar.right", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "贴边磁吸", "en" => "Snap to Edges" })
                            Spacer
                            Switch(id: mini_window_snap, label: tr! { "zh-Hans" => "贴边磁吸", "en" => "Snap to Edges" }, label_hidden: true, checked: app.mini_window_snap, style: switch) => app.set_mini_window_snap(app.mini_window_snap)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "外观", "en" => "Appearance" }, icon: "paintpalette", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "外观", "en" => "Appearance" })
                            Spacer
                            Picker(id: mini_window_theme, label: tr! { "zh-Hans" => "外观", "en" => "Appearance" }, label_hidden: true, selected: app.mini_window_theme, style: segmented) => app.set_mini_window_theme(app.mini_window_theme)
                        }
                        Column(padding_x: 16) { Divider }
                        Row(gap: 12, padding_x: 16, padding_y: 10, align: center) {
                            Column(width: 22, align: center) {
                                Stack(variant: quiet) {
                                    Label(title: tr! { "zh-Hans" => "文字效果", "en" => "Text Effect" }, icon: "captions.bubble", display: icon, font_size: 15)
                                }
                            }
                            Text(content: tr! { "zh-Hans" => "文字效果", "en" => "Text Effect" })
                            Spacer
                            Picker(id: mini_window_lyric_effect, label: tr! { "zh-Hans" => "文字效果", "en" => "Text Effect" }, label_hidden: true, selected: app.mini_window_lyric_effect, style: menu) => app.set_mini_window_lyric_effect(app.mini_window_lyric_effect)
                        }
                    }
                }
            }
        }
    }
}

/// Floating borderless Mini player window: 48 DIP main bar plus optional
/// 34 DIP inline volume strip and 300 DIP 10-row queue drawer.
#[component]
pub fn mini_window(app: enji::Client, #[session] draft: MiniDraft) -> impl View {
    ui! {
        Column(gap: 0, reduce_motion: app.low_power == LowPowerMode::On || (app.low_power == LowPowerMode::Auto && window.low_ram)) {
            Stack(height: 48) {
                Row(gap: 0, height: 48, padding_x: 5, align: center) {
                    mini_cover(app: app)
                    Row(gap: 0, padding_x: 8, height: 48, align: center) {
                        if window.hovered {
                            Spacer
                            Row(gap: 10, align: center) {
                                IconButton(id: mini_win_prev, icon: "backward.end.fill", font_size: 13, height: 26, prominence: plain, variant: mini_ctrl, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "上一首", "en" => "Previous" }) => app.previous_song()
                                if app.playing {
                                    IconButton(id: mini_win_pause, icon: "pause.fill", font_size: 13, height: 30, prominence: plain, variant: mini_play_ring, label: tr! { "zh-Hans" => "暂停", "en" => "Pause" }) => app.toggle()
                                } else {
                                    IconButton(id: mini_win_play, icon: "play.fill", font_size: 13, height: 30, prominence: plain, variant: mini_play_ring, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "播放", "en" => "Play" }) => app.toggle()
                                }
                                IconButton(id: mini_win_next, icon: "forward.end.fill", font_size: 13, height: 26, prominence: plain, variant: mini_ctrl, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "下一首", "en" => "Next" }) => app.next_song()
                            }
                            Spacer
                        } else {
                            Marquee(duration: app.mini_lyric_duration, paused: !app.playing, mode: overflow, align: center, reset_key: app.mini_lyric_key) {
                                Text(content: app.mini_lyric_text, font_size: app.mini_lyric_size, opacity: app.mini_lyric_opacity, bold: true, lines: 1, effect: app.mini_lyric_effect_name, font_family: app.lyric_font)
                            }
                        }
                    }
                    Row(gap: 4, align: center) {
                        Stack(width: 26, height: 26, align: center, opacity: if app.current_id != 0 { 1.0 } else { 0.38 }) {
                            if app.current_liked {
                                IconButton(id: mini_win_unlike, icon: "heart.fill", font_size: 13, height: 26, prominence: plain, variant: mini_btn_on, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "取消喜欢", "en" => "Unlike" }, nudge: app.current_liked) => app.toggle_like()
                            } else {
                                IconButton(id: mini_win_like, icon: "heart", font_size: 13, height: 26, prominence: plain, variant: mini_btn, enabled: app.current_id != 0, label: tr! { "zh-Hans" => "喜欢", "en" => "Like" }) => app.toggle_like()
                            }
                            ContextMenu {
                                MenuItem(id: mini_like_add_to_playlist, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus", enabled: app.current_id != 0) => app.choose_current_playlist()
                                MenuItem(id: mini_like_dislike, label: tr! { "zh-Hans" => "标为不喜欢", "en" => "Dislike" }, icon: "trash", enabled: app.netease && app.login == Login::In && app.current_id > 0) => app.dislike_current()
                            }
                        }
                        mini_volume_button(app: app)
                        if app.mini_playlist_open {
                            Stack(variant: mini_btn_active, width: 26, height: 26, align: center) {
                                IconButton(id: mini_win_playlist_on, icon: "list.bullet", font_size: 13, height: 26, prominence: plain, variant: mini_btn_on, label: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }) => app.toggle_mini_playlist()
                            }
                        } else {
                            Stack(width: 26, height: 26, align: center) {
                                IconButton(id: mini_win_playlist, icon: "list.bullet", font_size: 13, height: 26, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }) => app.toggle_mini_playlist()
                            }
                        }
                        Column(gap: 2, padding_x: 2, align: center) {
                            IconButton(id: mini_win_close, icon: "xmark", font_size: 10, height: 18, prominence: plain, variant: mini_close_btn, label: tr! { "zh-Hans" => "关闭 Mini 窗口", "en" => "Close Mini Window" }) => app.close_mini_window()
                            IconButton(id: mini_win_restore, icon: "square", font_size: 10, height: 18, prominence: plain, variant: mini_win_btn, label: tr! { "zh-Hans" => "还原主窗口", "en" => "Restore Main Window" }) => app.restore_from_mini()
                        }
                    }
                }
            }
            if app.mini_volume_open {
                mini_volume_strip(app: app)
            }
            if app.mini_playlist_open {
                mini_playlist_drawer(app: app)
            }
            Watch(value: app.mini_playlist_scroll_tick) => draft.queue_pos.set(app.queue_at)
            Watch(value: app.mini_playlist_open) => draft.queue_filter_open.set(false)
            Watch(value: app.mini_playlist_open) => draft.queue_filter.set("")
        }
    }
}

#[component]
pub fn mini_cover(app: enji::Client) -> impl View {
    ui! {
        Stack(width: 38, height: 38, align: center) {
            if let Some(song) = app.current {
                Image(source: song.cover, width: 38, height: 38, fit: cover, corner: 6)
                Canvas(width: 38, height: 38) {
                    Shape(kind: rounded, corner: 6, stroke: control.border, stroke_width: 1)
                }
            } else {
                Canvas(width: 38, height: 38) {
                    Shape(kind: rounded, corner: 6, fill: accent, opacity: 0.14)
                    Shape(kind: rounded, corner: 6, stroke: accent, stroke_width: 1, opacity: 0.30)
                }
                Label(title: tr! { "zh-Hans" => "未在播放", "en" => "Not Playing" }, icon: "music.note", display: icon, font_size: 16, color: accent)
            }
        }
    }
}

#[component]
pub fn mini_volume_button(app: enji::Client) -> impl View {
    ui! {
        Stack(width: 26, height: 26, align: center) {
            if app.mini_volume_open {
                Stack(variant: mini_btn_active, width: 26, height: 26, align: center) {
                    if app.volume < 1.0 {
                        IconButton(id: mini_win_vol_on_muted, icon: "speaker.slash.fill", font_size: 13, height: 26, prominence: plain, variant: mini_btn_on, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }) => app.toggle_mini_volume()
                    } else if app.volume < 50.0 {
                        IconButton(id: mini_win_vol_on_low, icon: "speaker.fill", font_size: 13, height: 26, prominence: plain, variant: mini_btn_on, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }) => app.toggle_mini_volume()
                    } else {
                        IconButton(id: mini_win_vol_on_high, icon: "speaker.wave.2", font_size: 13, height: 26, prominence: plain, variant: mini_btn_on, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }) => app.toggle_mini_volume()
                    }
                }
            } else if app.volume < 1.0 {
                IconButton(id: mini_win_vol_muted, icon: "speaker.slash.fill", font_size: 13, height: 26, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }) => app.toggle_mini_volume()
            } else if app.volume < 50.0 {
                IconButton(id: mini_win_vol_low, icon: "speaker.fill", font_size: 13, height: 26, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }) => app.toggle_mini_volume()
            } else {
                IconButton(id: mini_win_vol_high, icon: "speaker.wave.2", font_size: 13, height: 26, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }) => app.toggle_mini_volume()
            }
            WheelUp => app.step_volume(true)
            WheelDown => app.step_volume(false)
        }
    }
}

#[component]
pub fn mini_volume_strip(app: enji::Client) -> impl View {
    ui! {
        Column(gap: 0, height: 34) {
            Divider
            Stack(height: 33) {
                Canvas {
                    Shape(kind: rect, fill: fill.subtle, opacity: 0.45)
                }
                Row(gap: 8, padding_x: 12, height: 33, align: center) {
                    if app.volume < 1.0 {
                        IconButton(id: mini_win_unmute, icon: "speaker.slash.fill", font_size: 13, height: 26, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "取消静音", "en" => "Unmute" }) => app.toggle_mute()
                    } else if app.volume < 50.0 {
                        IconButton(id: mini_win_mute_low, icon: "speaker.fill", font_size: 13, height: 26, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "静音", "en" => "Mute" }) => app.toggle_mute()
                    } else {
                        IconButton(id: mini_win_mute_high, icon: "speaker.wave.2", font_size: 13, height: 26, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "静音", "en" => "Mute" }) => app.toggle_mute()
                    }
                    Slider(id: mini_win_volume_slider, label: tr! { "zh-Hans" => "音量", "en" => "Volume" }, label_hidden: true, current: app.volume, continuous: true, min: 0, max: 100, step: 1) => app.set_volume(app.volume)
                    Column(width: 34, align: trailing) {
                        Text(content: tr! { "zh-Hans" => "{value}%", "en" => "{value}%"; value: app.volume }, font_size: 11, emphasis: secondary, lines: 1)
                    }
                }
                WheelUp => app.step_volume(true)
                WheelDown => app.step_volume(false)
            }
        }
    }
}

#[component]
pub fn mini_playlist_drawer(app: enji::Client, #[session] draft: MiniDraft) -> impl View {
    ui! {
        Column(gap: 0, height: 300) {
            Divider
            if app.mini_has_queue {
                if draft.queue_filter_open {
                    Row(gap: 4, padding_x: 8, padding_y: 4, align: center) {
                        Search(id: mini_queue_filter_input, value: draft.queue_filter, prompt: tr! { "zh-Hans" => "筛选歌曲", "en" => "Filter songs" }, height: 26, font_size: 12, auto_focus: true)
                        IconButton(id: close_mini_queue_filter, icon: "xmark", font_size: 11, height: 22, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "关闭筛选", "en" => "Close Filter" }) => draft.queue_filter_open.set(false)
                    }
                } else {
                    Row(gap: 6, padding_x: 10, padding_y: 2, height: 26, align: center) {
                        Text(content: tr! { "zh-Hans" => "播放列表", "en" => "Queue" }, font_size: 11, emphasis: secondary)
                        Spacer
                        IconButton(id: open_mini_queue_filter, icon: "magnifyingglass", font_size: 11, height: 22, prominence: plain, variant: mini_btn, label: tr! { "zh-Hans" => "筛选队列", "en" => "Filter Queue" }) => draft.queue_filter_open.set(true)
                    }
                }
                Divider
                if draft.queue_filter == "" {
                    ScrollView(position: draft.queue_pos, anchor: 0.33) {
                        Column(gap: 0) {
                            ForEach(items: app.mini_queue, key: index) |row| {
                                mini_queue_row(app: app, row: row)
                            }
                        }
                    }
                } else {
                    Query(id: mini_queue_filter_query, query: app.filter_mini_queue(draft.queue_filter)) |res| {
                        Column(gap: 0) {
                            Row(padding_x: 10, padding_y: 3, align: center) {
                                Text(content: tr! { "zh-Hans" => "{matched} / {total}", "en" => "{matched} / {total}"; matched: res.matched, total: res.total }, font_size: 11, emphasis: secondary)
                                Spacer
                            }
                            if res.matched > 0 {
                                ScrollView {
                                    Column(gap: 0) {
                                        ForEach(items: res.rows, key: index) |row| {
                                            mini_queue_row(app: app, row: row)
                                        }
                                    }
                                }
                            } else {
                                Spacer
                                Column(gap: 6, align: center) {
                                    Text(content: tr! { "zh-Hans" => "无匹配结果", "en" => "No Matches" }, font_size: 12, emphasis: secondary)
                                    Button(id: clear_mini_queue_filter, label: tr! { "zh-Hans" => "清除筛选", "en" => "Clear Filter" }, shape: capsule, height: 26) => draft.queue_filter.set("")
                                }
                                Spacer
                            }
                        }
                    }
                }
                Shortcut(key: "cmd+f") => draft.queue_filter_open.set(true)
                Shortcut(key: "escape", enabled: draft.queue_filter_open) => draft.queue_filter_open.set(false)
            } else {
                Stack(height: 299, align: center) {
                    Text(content: tr! { "zh-Hans" => "播放列表为空", "en" => "Queue is Empty" }, font_size: 12, emphasis: secondary)
                }
            }
            if !draft.queue_filter_open {
                Watch(value: true) => draft.queue_filter.set("")
            }
        }
    }
}

#[component]
pub fn mini_queue_row(app: enji::Client, row: enji::MiniQueueRow) -> impl View {
    ui! {
        Button(id: mini_win_queue_row, label: row.name, variant: mini_row, width: fill) {
            Stack(height: 30) {
                if row.current {
                    Canvas {
                        Shape(kind: rect, fill: accent, opacity: 0.18)
                    }
                } else if row.alt {
                    Canvas {
                        Shape(kind: rect, fill: fill.subtle, opacity: 0.42)
                    }
                }
                Row(gap: 0, height: 30, align: center) {
                    Column(width: 22, align: center) {
                        if row.current {
                            Label(title: tr! { "zh-Hans" => "正在播放", "en" => "Playing" }, icon: "play.fill", display: icon, font_size: 8, color: accent)
                        }
                    }
                    Row(gap: 6, align: center) {
                        if row.vip {
                            vip_badge(member: app.member)
                        }
                        Text(content: row.name, font_size: 12, bold: row.current, lines: 1, font_family: app.track_font)
                        if row.artists != "" {
                            Text(content: row.artists, font_size: 11, emphasis: secondary, lines: 1, font_family: app.track_font)
                        }
                    }
                    Spacer
                    Column(width: 46, padding_x: 10, align: trailing) {
                        Text(content: row.duration, font_size: 11, emphasis: tertiary, lines: 1)
                    }
                }
            }
            ContextMenu {
                MenuItem(id: mini_queue_add_playlist, label: tr! { "zh-Hans" => "添加到歌单…", "en" => "Add to Playlist…" }, icon: "plus") => app.choose_playlist(Source::Queue, row.index)
            }
        } => app.play_queued(row.index)
    }
}

/// Top attached hover strip showing the active lyric line.
#[component]
pub fn mini_lyric_strip(app: enji::Client) -> impl View {
    ui! {
        Stack(height: 28, align: center) {
            if app.mini_window_blur {
                Canvas {
                    Shape(kind: rounded, corner: 6, fill: surface.panel, opacity: 0.80)
                    Shape(kind: rounded, corner: 6, stroke: control.border, stroke_width: 1)
                }
            } else {
                Canvas {
                    Shape(kind: rounded, corner: 6, fill: surface.panel, opacity: 0.98)
                    Shape(kind: rounded, corner: 6, stroke: control.border, stroke_width: 1)
                }
            }
            Row(padding_x: 12, align: center) {
                Marquee(duration: app.mini_lyric_duration, paused: !app.playing, mode: overflow, align: center, reset_key: app.mini_lyric_key) {
                    Text(content: app.mini_lyric_text, font_size: app.mini_lyric_size, opacity: app.mini_lyric_opacity, bold: true, lines: 1, effect: app.mini_lyric_effect_name, font_family: app.lyric_font)
                }
            }
        }
    }
}

/// Bottom attached hover strip showing `<Title> - <Artists>` when no drawer is open.
#[component]
pub fn mini_info_strip(app: enji::Client) -> impl View {
    ui! {
        Stack(height: 26, align: center) {
            if app.mini_window_blur {
                Canvas {
                    Shape(kind: rounded, corner: 6, fill: surface.panel, opacity: 0.80)
                    Shape(kind: rounded, corner: 6, stroke: control.border, stroke_width: 1)
                }
            } else {
                Canvas {
                    Shape(kind: rounded, corner: 6, fill: surface.panel, opacity: 0.98)
                    Shape(kind: rounded, corner: 6, stroke: control.border, stroke_width: 1)
                }
            }
            Row(gap: 4, padding_x: 12, align: center) {
                Spacer
                if let Some(song) = app.current {
                    Text(content: song.name, font_size: 12, lines: 1, font_family: app.track_font)
                    if song.artists != "" {
                        Text(content: tr! { "zh-Hans" => "- {artists}", "en" => "- {artists}"; artists: song.artists }, font_size: 12, emphasis: secondary, lines: 1, font_family: app.track_font)
                    }
                } else {
                    Text(content: tr! { "zh-Hans" => "未在播放", "en" => "Not Playing" }, font_size: 12, emphasis: tertiary, lines: 1)
                }
                Spacer
            }
        }
    }
}
