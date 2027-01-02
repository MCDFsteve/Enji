//! The protocol of Enji Music: what the interface shows, and the commands
//! that change it. The interface and the command line use the same commands.

#[bern::protocol(namespace = "enji", version = 1)]
pub mod enji {
    use bern::prelude::*;

    /// One singer of a song, with their NetEase id when known.
    #[value]
    pub struct SongArtist {
        pub id: i64,
        #[content]
        pub name: String,
    }

    /// A song in a list, and its place there, to play the list from it.
    #[value]
    pub struct Song {
        pub id: i64,
        pub index: i64,
        /// Its number in the list, from 1.
        pub rank: i64,
        #[content]
        pub name: String,
        #[content]
        pub artists: String,
        pub artist_list: Vec<SongArtist>,
        #[content]
        pub album: String,
        pub cover: MediaSource,
        /// The cover large and sharp, for the playing song.
        pub artwork: MediaSource,
        /// Length in seconds.
        pub seconds: f64,
        #[content]
        pub duration: String,
        /// Grey on NetEase: there is no right to play it.
        pub unavailable: bool,
        /// Needs a NetEase VIP membership (or album purchase) to play in full.
        pub vip: bool,
        pub album_id: i64,
        pub artist_id: i64,
        /// The URL of the file on this device for a song from a local
        /// folder; empty for a song only on NetEase.
        pub file: String,
        /// How many times it was played: here, or on NetEase where its own
        /// count is higher.
        pub plays: i64,
        /// When it went into the list it is in (a playlist, the local
        /// folders), in milliseconds since 1970; 0 when not known.
        pub added: i64,
        /// Its place in its list as the list itself orders it, from 0.
        pub place: i64,
        /// Enji downloaded it: its file is in the downloads folder.
        pub downloaded: bool,
    }

    /// An album: its cover, and its singer and year.
    #[value]
    pub struct Album {
        pub id: i64,
        #[content]
        pub name: String,
        pub cover: MediaSource,
        #[content]
        pub detail: String,
        pub artist_id: i64,
    }

    /// A singer, with how many songs and albums.
    #[value]
    pub struct Artist {
        pub id: i64,
        #[content]
        pub name: String,
        pub picture: MediaSource,
        #[content]
        pub detail: String,
    }

    /// A NetEase user, with their picture and signature.
    #[value]
    pub struct User {
        pub id: i64,
        #[content]
        pub nickname: String,
        pub avatar: MediaSource,
        #[content]
        pub signature: String,
    }

    /// A NetEase account saved on this device for switching.
    #[value]
    pub struct SavedAccount {
        pub uid: i64,
        #[content]
        pub nickname: String,
        pub avatar: MediaSource,
        pub active: bool,
    }

    /// What shows over the page: a playlist, an album, a singer or a user
    /// opened from it, the last opened on top.
    #[value]
    pub enum Detail {
        #[label(tr! { "zh-Hans" => "页面", "en" => "Page" })]
        Page,
        #[label(tr! { "zh-Hans" => "歌单", "en" => "Playlist" })]
        Playlist,
        #[label(tr! { "zh-Hans" => "专辑", "en" => "Album" })]
        Album,
        #[label(tr! { "zh-Hans" => "歌手", "en" => "Artist" })]
        Artist,
        #[label(tr! { "zh-Hans" => "账号", "en" => "Account" })]
        Account,
        #[label(tr! { "zh-Hans" => "用户", "en" => "User" })]
        User,
    }

    /// A folder whose music is in the local library.
    #[value]
    pub struct Folder {
        pub key: i64,
        /// Where it is on this device; empty for a folder the system holds,
        /// such as one from Android's picker.
        #[content]
        pub path: String,
        #[content]
        pub name: String,
        pub count: i64,
    }

    /// A song played, when it was last, and how many times.
    #[value]
    pub struct Played {
        pub key: i64,
        pub song: Song,
        #[content]
        pub when: String,
        pub plays: i64,
    }

    /// A comment on the playing song.
    #[value]
    pub struct Comment {
        pub id: i64,
        #[content]
        pub user: String,
        pub avatar: MediaSource,
        #[content]
        pub content: String,
        /// How many liked it, short, as `1.2万`.
        #[content]
        pub likes: String,
        #[content]
        pub time: String,
    }

    /// About the playing song: its album and its singer.
    #[value]
    pub struct Details {
        pub album_id: i64,
        #[content]
        pub album: String,
        pub album_cover: MediaSource,
        #[content]
        pub released: String,
        #[content]
        pub company: String,
        #[content]
        pub album_description: String,
        pub artist_id: i64,
        #[content]
        pub artist: String,
        pub artists: Vec<SongArtist>,
        pub artist_picture: MediaSource,
        #[content]
        pub artist_description: String,
    }

    /// What follows a song: the list again, the same song, or the list in
    /// a shuffled order.
    #[value]
    pub enum PlayMode {
        #[label(tr! { "zh-Hans" => "列表循环", "en" => "Repeat All" })]
        RepeatAll,
        #[label(tr! { "zh-Hans" => "单曲循环", "en" => "Repeat One" })]
        RepeatOne,
        #[label(tr! { "zh-Hans" => "随机播放", "en" => "Shuffle" })]
        Shuffle,
        /// NetEase's heart mode: after the playing song, songs it picks for
        /// the account.
        #[label(tr! { "zh-Hans" => "心动模式", "en" => "Heart Mode" })]
        Heart,
    }

    /// What the playing page shows beside the cover.
    #[value]
    pub enum Panel {
        #[label(tr! { "zh-Hans" => "歌词", "en" => "Lyrics" })]
        Lyrics,
        #[label(tr! { "zh-Hans" => "评论", "en" => "Comments" })]
        Comments,
        #[label(tr! { "zh-Hans" => "详情", "en" => "Details" })]
        Details,
    }

    /// How the songs of a list are ordered.
    #[value]
    pub enum SongOrder {
        #[label(tr! { "zh-Hans" => "默认顺序", "en" => "Default" })]
        Default,
        #[label(tr! { "zh-Hans" => "播放次数", "en" => "Most Played" })]
        Plays,
        #[label(tr! { "zh-Hans" => "歌曲名", "en" => "Title" })]
        Name,
        #[label(tr! { "zh-Hans" => "歌手", "en" => "Artist" })]
        Artist,
        #[label(tr! { "zh-Hans" => "收藏时间", "en" => "Date Added" })]
        Added,
    }

    /// The quality songs are fetched in; above 320k only for members. Not
    /// every tier exists for every song, and the service may serve a lower
    /// one than asked for: the playing song's format says what was served.
    #[value]
    pub enum Quality {
        #[label(tr! { "zh-Hans" => "标准", "en" => "Standard" })]
        Standard,
        #[label(tr! { "zh-Hans" => "较高", "en" => "Higher" })]
        Higher,
        #[label(tr! { "zh-Hans" => "极高", "en" => "Very High" })]
        Exhigh,
        #[label(tr! { "zh-Hans" => "无损", "en" => "Lossless" })]
        Lossless,
        #[label(tr! { "zh-Hans" => "Hi-Res", "en" => "Hi-Res" })]
        Hires,
        #[label(tr! { "zh-Hans" => "高清臻音", "en" => "HD Audio" })]
        Jyeffect,
        #[label(tr! { "zh-Hans" => "超清母带", "en" => "Ultra Master" })]
        Jymaster,
        #[label(tr! { "zh-Hans" => "沉浸环绕声", "en" => "Immersive" })]
        Sky,
        #[label(tr! { "zh-Hans" => "臻音全景声", "en" => "Audio Vivid" })]
        Vivid,
    }

    /// What closing the window does, where the system has a place to stay.
    #[value]
    pub enum CloseAction {
        #[label(tr! { "zh-Hans" => "退出", "en" => "Quit" })]
        Quit,
        #[label(tr! { "zh-Hans" => "留在后台", "en" => "Stay in the Background" })]
        Background,
    }

    #[value]
    pub enum DesktopLyricEffect {
        #[label(tr! { "zh-Hans" => "无", "en" => "None" })]
        None,
        #[label(tr! { "zh-Hans" => "阴影", "en" => "Shadow" })]
        Shadow,
        #[label(tr! { "zh-Hans" => "描边", "en" => "Outline" })]
        Outline,
    }

    #[value]
    pub enum DesktopLyricValue {
        PrimarySize,
        SecondarySize,
        Opacity,
    }

    #[value]
    pub struct DesktopLyricStyle {
        pub primary_size: f64,
        pub secondary_size: f64,
        pub primary_rgb: i64,
        pub secondary_rgb: i64,
        /// Percent (0–100), independent of the overlay button bar.
        pub opacity: f64,
        pub effect: DesktopLyricEffect,
    }

    #[value]
    pub enum Appearance {
        #[label(tr! { "zh-Hans" => "自动", "en" => "Auto" })]
        System,
        #[label(tr! { "zh-Hans" => "浅色", "en" => "Light" })]
        Light,
        #[label(tr! { "zh-Hans" => "深色", "en" => "Dark" })]
        Dark,
    }

    /// Appearance override for the floating Mini window.
    #[value]
    pub enum MiniWindowTheme {
        #[label(tr! { "zh-Hans" => "跟随外观", "en" => "Follow App" })]
        Follow,
        #[label(tr! { "zh-Hans" => "浅色", "en" => "Light" })]
        Light,
        #[label(tr! { "zh-Hans" => "深色", "en" => "Dark" })]
        Dark,
    }

    /// A selectable font family option for the font pickers.
    #[value]
    pub struct FontOption {
        pub family: String,
        #[content]
        pub label: String,
    }

    /// A user-imported custom font file stored in the app's fonts directory.
    #[value]
    pub struct CustomFont {
        pub file: String,
        #[content]
        pub family: String,
        #[content]
        pub families: Vec<String>,
    }

    /// Minimum severity level captured and displayed in the runtime log viewer.
    #[value]
    pub enum RuntimeLogLevel {
        #[label(tr! { "zh-Hans" => "追踪", "en" => "Trace" })]
        Trace,
        #[label(tr! { "zh-Hans" => "调试", "en" => "Debug" })]
        Debug,
        #[label(tr! { "zh-Hans" => "信息", "en" => "Info" })]
        Info,
        #[label(tr! { "zh-Hans" => "警告", "en" => "Warn" })]
        Warn,
        #[label(tr! { "zh-Hans" => "错误", "en" => "Error" })]
        Error,
    }

    /// One captured runtime log line formatted for display and copying.
    #[value]
    pub struct RuntimeLogEntry {
        pub seq: i64,
        #[content]
        pub time: String,
        pub level: RuntimeLogLevel,
        #[content]
        pub level_label: String,
        #[content]
        pub source: String,
        #[content]
        pub target: String,
        #[content]
        pub message: String,
        #[content]
        pub raw_line: String,
    }

    /// Filtered snapshot of the in-memory runtime log buffer.
    #[value]
    pub struct RuntimeLogSnapshot {
        pub entries: Vec<RuntimeLogEntry>,
        pub latest_seq: i64,
        pub dropped: i64,
        pub has_entries: bool,
    }

    /// Compact queue row rendered in the Mini window's 10-row drawer.
    #[value]
    pub struct MiniQueueRow {
        pub index: i64,
        #[content]
        pub name: String,
        #[content]
        pub artists: String,
        #[content]
        pub duration: String,
        /// Odd row flag for zebra striping.
        pub alt: bool,
        /// Whether this row is the currently playing track.
        pub current: bool,
        /// Whether this row requires VIP to stream in full (and has no local copy).
        pub vip: bool,
    }

    /// Whether visual effects and lyric animations run in low performance mode:
    /// `Auto` follows `window.low_ram`, while `Off` and `On` override it.
    #[value]
    pub enum LowPowerMode {
        Auto,
        Off,
        On,
    }

    /// Five discrete lyric text sizes for the full-screen player.
    #[value]
    pub enum LyricSize {
        #[label(tr! { "zh-Hans" => "极小", "en" => "XS" })]
        ExtraSmall,
        #[label(tr! { "zh-Hans" => "小", "en" => "S" })]
        Small,
        #[label(tr! { "zh-Hans" => "标准", "en" => "M" })]
        Standard,
        #[label(tr! { "zh-Hans" => "大", "en" => "L" })]
        Large,
        #[label(tr! { "zh-Hans" => "特大", "en" => "XL" })]
        ExtraLarge,
    }

    /// What kind of text a clipboard copy command copies, so the toast names it.
    #[value]
    pub enum CopyKind {
        SongName,
        ArtistName,
        LyricText,
        LyricTranslation,
        Comment,
    }

    /// Horizontal alignment of lyrics in the player.
    #[value]
    pub enum LyricAlign {
        #[label(tr! { "zh-Hans" => "左对齐", "en" => "Left" })]
        Leading,
        #[label(tr! { "zh-Hans" => "居中", "en" => "Center" })]
        Center,
        #[label(tr! { "zh-Hans" => "右对齐", "en" => "Right" })]
        Trailing,
    }

    /// Derived typography sizes and vertical padding for the active `LyricSize`.
    #[value]
    pub struct LyricMetrics {
        pub desktop_current: i64,
        pub desktop_other: i64,
        pub desktop_tr_current: i64,
        pub desktop_tr_other: i64,
        pub compact_current: i64,
        pub compact_other: i64,
        pub compact_tr: i64,
        pub padding_y: i64,
    }

    #[value]
    pub struct Playlist {
        pub id: i64,
        #[content]
        pub name: String,
        pub cover: MediaSource,
        /// Songs and owner, or how often a chart is updated.
        #[content]
        pub detail: String,
        /// The account made it, so it can add songs to it and delete it.
        pub owned: bool,
        /// The account's 我喜欢的音乐: the songs it likes.
        pub liked: bool,
    }

    /// A line of the lyrics: when it is sung, and its translation if any.
    #[value]
    pub struct LyricLine {
        pub key: i64,
        pub time: f64,
        #[content]
        pub text: String,
        #[content]
        pub translation: String,
        pub translated: bool,
        /// It is the line being sung.
        pub current: bool,
        /// How its words light up, as `Text(lit_path:)` takes it; empty when
        /// they are not timed.
        #[content]
        pub word_path: String,
        /// JSON character ranges and their readings, as Text(ruby:) takes it.
        #[content]
        pub ruby: String,
        /// How blurred it is: none for the sung line, a little for those
        /// beside it, more towards the edges, none while the lyrics are
        /// browsed.
        pub blur: f64,
    }

    /// Settings and actions use ids local to their declaring plugin. Labels
    /// and enum options are content supplied by that plugin, not UI strings.
    #[value]
    pub struct PluginSwitch {
        pub id: String,
        #[content]
        pub label: String,
        pub value: bool,
    }

    #[value]
    pub struct PluginNumber {
        pub id: String,
        #[content]
        pub label: String,
        /// The setting in the plugin's own units.
        pub value: f64,
        /// The same value in the native slider's fixed range, 0 to 1.
        pub position: f64,
    }

    #[value]
    pub struct PluginOption {
        #[content]
        pub value: String,
    }

    #[value]
    pub struct PluginChoice {
        pub id: String,
        #[content]
        pub label: String,
        #[content]
        pub value: String,
        pub options: Vec<PluginOption>,
    }

    #[value]
    pub struct PluginAction {
        pub id: String,
        #[content]
        pub label: String,
    }

    /// An installed plugin.
    #[value]
    pub struct Plugin {
        #[content]
        pub id: String,
        #[content]
        pub name: String,
        #[content]
        pub version: String,
        #[content]
        pub description: String,
        #[content]
        pub author: String,
        pub enabled: bool,
        /// It works on this system.
        pub fits: bool,
        /// The systems it works on, when not all, such as `Windows`.
        #[content]
        pub platforms: String,
        /// Write capabilities requested by the installed manifest, including
        /// when the plugin is disabled. Only enabled gain providers are selectable.
        pub playback_control: bool,
        pub audio_gain: bool,
        pub switches: Vec<PluginSwitch>,
        pub numbers: Vec<PluginNumber>,
        pub choices: Vec<PluginChoice>,
        pub track_actions: Vec<PluginAction>,
        pub player_actions: Vec<PluginAction>,
    }

    /// What NetEase says of the signed-in account, its numbers as they
    /// read.
    #[value]
    pub struct Profile {
        pub id: i64,
        #[content]
        pub signature: String,
        pub level: i64,
        /// How many songs it has listened to.
        #[content]
        pub songs: String,
        /// How long it has listened, in whole hours.
        #[content]
        pub hours: String,
        /// How long it has been on NetEase.
        #[content]
        pub years: String,
        #[content]
        pub follows: String,
        #[content]
        pub fans: String,
        #[content]
        pub events: String,
        #[content]
        pub own_playlists: String,
        #[content]
        pub saved_playlists: String,
        #[content]
        pub artists: String,
        /// How far it is to the next level, in songs.
        #[content]
        pub level_songs: String,
        #[content]
        pub level_goal: String,
        pub level_progress: f64,
        /// Its membership: the badge, and until when; empty without one.
        pub vip_badge: MediaSource,
        #[content]
        pub vip_until: String,
    }

    /// A year of listening, and whether NetEase has its annual report.
    #[value]
    pub struct ListenYear {
        pub year: i64,
        #[content]
        pub name: String,
        #[content]
        pub hours: String,
        /// How much of the longest year it was.
        pub share: f64,
        pub has_report: bool,
    }

    /// A medal the account has.
    #[value]
    pub struct Medal {
        pub id: i64,
        #[content]
        pub name: String,
        pub picture: MediaSource,
    }

    /// Which listening the account page ranks.
    #[value]
    pub enum TopRange {
        #[label(tr! { "zh-Hans" => "全部", "en" => "All Time" })]
        All,
        #[label(tr! { "zh-Hans" => "本周", "en" => "This Week" })]
        Week,
    }

    /// Someone in the room listened together in.
    #[value]
    pub struct TogetherUser {
        pub id: i64,
        #[content]
        pub name: String,
        pub avatar: MediaSource,
    }

    /// A plugin the plugin market lists.
    #[value]
    pub struct Offer {
        #[content]
        pub id: String,
        #[content]
        pub name: String,
        #[content]
        pub version: String,
        #[content]
        pub description: String,
        #[content]
        pub author: String,
        pub installed: bool,
        /// A newer version than the installed one.
        pub newer: bool,
        pub fits: bool,
        #[content]
        pub platforms: String,
        /// What this version in the market declares, before installation or update.
        pub playback_control: bool,
        pub audio_gain: bool,
    }

    /// A song being downloaded, and how far along.
    #[value]
    pub struct Download {
        pub id: i64,
        #[content]
        pub name: String,
        #[content]
        pub artists: String,
        /// From 0 to 1.
        pub progress: f64,
    }

    /// The list a song is played from.
    #[value]
    pub enum Source {
        #[label(tr! { "zh-Hans" => "每日推荐", "en" => "Daily" })]
        Daily,
        #[label(tr! { "zh-Hans" => "歌单", "en" => "Playlist" })]
        Playlist,
        #[label(tr! { "zh-Hans" => "搜索结果", "en" => "Search" })]
        Search,
        #[label(tr! { "zh-Hans" => "本地音乐", "en" => "Local Music" })]
        Local,
        #[label(tr! { "zh-Hans" => "本地搜索结果", "en" => "Local Results" })]
        LocalResults,
        #[label(tr! { "zh-Hans" => "播放记录", "en" => "History" })]
        History,
        #[label(tr! { "zh-Hans" => "专辑", "en" => "Album" })]
        Album,
        #[label(tr! { "zh-Hans" => "最常听", "en" => "Most Played" })]
        Top,
        #[label(tr! { "zh-Hans" => "歌手的热门歌曲", "en" => "Artist's Top Songs" })]
        Artist,
        #[label(tr! { "zh-Hans" => "用户听歌排行", "en" => "User's Most Played" })]
        UserTop,
        #[label(tr! { "zh-Hans" => "播放列表", "en" => "Queue" })]
        Queue,
    }

    #[value]
    pub enum Login {
        #[label(tr! { "zh-Hans" => "未登录", "en" => "Signed out" })]
        Out,
        #[label(tr! { "zh-Hans" => "正在获取二维码", "en" => "Getting the code" })]
        Loading,
        #[label(tr! { "zh-Hans" => "等待扫码", "en" => "Waiting for the scan" })]
        Waiting,
        #[label(tr! { "zh-Hans" => "已扫码", "en" => "Scanned" })]
        Scanned,
        #[label(tr! { "zh-Hans" => "二维码已失效", "en" => "Code expired" })]
        Expired,
        #[label(tr! { "zh-Hans" => "已登录", "en" => "Signed in" })]
        In,
    }

    /// Every action that can be bound to a keyboard shortcut.
    #[value]
    pub enum KeyAction {
        #[label(tr! { "zh-Hans" => "播放 / 暂停", "en" => "Play / Pause" })]
        PlayPause,
        #[label(tr! { "zh-Hans" => "上一首", "en" => "Previous" })]
        PreviousSong,
        #[label(tr! { "zh-Hans" => "下一首", "en" => "Next" })]
        NextSong,
        #[label(tr! { "zh-Hans" => "提高音量", "en" => "Volume Up" })]
        VolumeUp,
        #[label(tr! { "zh-Hans" => "降低音量", "en" => "Volume Down" })]
        VolumeDown,
        #[label(tr! { "zh-Hans" => "静音", "en" => "Mute" })]
        Mute,
        #[label(tr! { "zh-Hans" => "切换播放方式", "en" => "Next Play Mode" })]
        NextMode,
        #[label(tr! { "zh-Hans" => "喜欢 / 取消喜欢", "en" => "Like / Unlike" })]
        ToggleLike,
        #[label(tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" })]
        DesktopLyrics,
        #[label(tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" })]
        MiniWindow,
        #[label(tr! { "zh-Hans" => "增大歌词字号", "en" => "Larger Lyrics" })]
        LyricLarger,
        #[label(tr! { "zh-Hans" => "减小歌词字号", "en" => "Smaller Lyrics" })]
        LyricSmaller,
        #[label(tr! { "zh-Hans" => "标准歌词字号", "en" => "Standard Lyric Size" })]
        LyricReset,
        #[label(tr! { "zh-Hans" => "打开设置", "en" => "Open Settings" })]
        OpenSettings,
    }

    /// Every action's keyboard shortcut, as Bern writes shortcuts
    /// (`cmd+left`, `space`); empty for none.
    #[value]
    pub struct KeyBindings {
        pub play_pause: String,
        pub previous_song: String,
        pub next_song: String,
        pub volume_up: String,
        pub volume_down: String,
        pub mute: String,
        pub next_mode: String,
        pub toggle_like: String,
        pub desktop_lyrics: String,
        pub mini_window: String,
        pub lyric_larger: String,
        pub lyric_smaller: String,
        pub lyric_reset: String,
        pub open_settings: String,
    }

    /// Every background-friendly action that can be bound to a system-wide
    /// global shortcut.
    #[value]
    pub enum GlobalKeyAction {
        #[label(tr! { "zh-Hans" => "播放 / 暂停", "en" => "Play / Pause" })]
        PlayPause,
        #[label(tr! { "zh-Hans" => "上一首", "en" => "Previous" })]
        PreviousSong,
        #[label(tr! { "zh-Hans" => "下一首", "en" => "Next" })]
        NextSong,
        #[label(tr! { "zh-Hans" => "提高音量", "en" => "Volume Up" })]
        VolumeUp,
        #[label(tr! { "zh-Hans" => "降低音量", "en" => "Volume Down" })]
        VolumeDown,
        #[label(tr! { "zh-Hans" => "静音", "en" => "Mute" })]
        Mute,
        #[label(tr! { "zh-Hans" => "切换播放方式", "en" => "Next Play Mode" })]
        NextMode,
        #[label(tr! { "zh-Hans" => "喜欢 / 取消喜欢", "en" => "Like / Unlike" })]
        ToggleLike,
        #[label(tr! { "zh-Hans" => "桌面歌词", "en" => "Desktop Lyrics" })]
        DesktopLyrics,
        #[label(tr! { "zh-Hans" => "Mini 窗口", "en" => "Mini Window" })]
        MiniWindow,
    }

    /// Every global action's system-wide shortcut (`cmd+alt+p`, etc.); empty for none.
    #[value]
    pub struct GlobalKeyBindings {
        pub play_pause: String,
        pub previous_song: String,
        pub next_song: String,
        pub volume_up: String,
        pub volume_down: String,
        pub mute: String,
        pub next_mode: String,
        pub toggle_like: String,
        pub desktop_lyrics: String,
        pub mini_window: String,
    }

    /// Localized feedback shown when editing or resetting keyboard shortcuts.
    #[value]
    pub enum ShortcutNotice {
        #[label(tr! { "zh-Hans" => "{keys} 已用于「{action}」，没有更改", "en" => "{keys} already does “{action}”; nothing changed" })]
        Taken {
            #[content]
            keys: String,
            action: KeyAction,
        },
        #[label(tr! { "zh-Hans" => "快捷键已全部恢复默认", "en" => "Every shortcut is back to its default" })]
        Reset,
        #[label(tr! { "zh-Hans" => "{keys} 已用于全局「{action}」，没有更改", "en" => "{keys} already does global “{action}”; nothing changed" })]
        GlobalTaken {
            #[content]
            keys: String,
            action: GlobalKeyAction,
        },
        #[label(tr! { "zh-Hans" => "{keys} 已被其他应用或系统占用，未能注册", "en" => "{keys} is already used by another app or the system" })]
        GlobalSystemTaken {
            #[content]
            keys: String,
        },
        #[label(tr! { "zh-Hans" => "全局快捷键需要包含至少一个修饰键", "en" => "Global shortcuts require at least one modifier key" })]
        GlobalNeedsModifier,
        #[label(tr! { "zh-Hans" => "全局快捷键已全部恢复默认", "en" => "Every global shortcut is back to its default" })]
        GlobalReset,
    }

    /// Synchronously filtered list of songs (preserving original `Song.index`).
    #[value]
    pub struct FilteredSongs {
        pub songs: Vec<Song>,
        pub matched: i64,
        pub total: i64,
    }

    /// Synchronously filtered play history entries (preserving original `Played.key`).
    #[value]
    pub struct FilteredHistory {
        pub items: Vec<Played>,
        pub matched: i64,
        pub total: i64,
    }

    /// Synchronously filtered Mini window queue rows (preserving original `MiniQueueRow.index`).
    #[value]
    pub struct FilteredMiniQueue {
        pub rows: Vec<MiniQueueRow>,
        pub matched: i64,
        pub total: i64,
    }

    /// Synchronously filtered library playlists and saved albums.
    #[value]
    pub struct FilteredLibrary {
        pub liked_list: Option<Playlist>,
        pub created: Vec<Playlist>,
        pub collected: Vec<Playlist>,
        pub collected_albums: Vec<Album>,
        pub local_liked_list: Option<Playlist>,
        pub local_playlists: Vec<Playlist>,
        pub matched: i64,
        pub total: i64,
    }

    /// Synchronously filtered playlists for the "Add to Playlist" chooser.
    #[value]
    pub struct FilteredChooser {
        pub local_liked_list: Option<Playlist>,
        pub local_playlists: Vec<Playlist>,
        pub owned_cloud: Vec<Playlist>,
        pub matched: i64,
        pub total: i64,
    }

    /// Synchronously filtered artist top songs and albums.
    #[value]
    pub struct FilteredArtist {
        pub songs: Vec<Song>,
        pub albums: Vec<Album>,
        pub matched_songs: i64,
        pub matched_albums: i64,
        pub total_songs: i64,
        pub total_albums: i64,
    }

    /// Synchronously filtered user playlists and top songs.
    #[value]
    pub struct FilteredUser {
        pub created_playlists: Vec<Playlist>,
        pub subscribed_playlists: Vec<Playlist>,
        pub top_songs: Vec<Song>,
        pub matched: i64,
        pub total: i64,
    }

    /// Synchronously filtered font picker options and custom imported fonts.
    #[value]
    pub struct FilteredFonts {
        pub font_options: Vec<FontOption>,
        pub custom_fonts: Vec<CustomFont>,
        pub matched: i64,
        pub total: i64,
    }

    /// Synchronously filtered installed plugins and market offers.
    #[value]
    pub struct FilteredPlugins {
        pub plugins: Vec<Plugin>,
        pub offers: Vec<Offer>,
        pub matched: i64,
        pub total: i64,
    }

    #[state]
    pub struct State {
        pub login: Login,
        #[content]
        pub nickname: String,
        pub avatar: MediaSource,
        /// Whether the signed-in account currently holds a NetEase VIP membership.
        pub member: bool,
        /// The QR code to scan with the NetEase app while signing in, and who
        /// scanned it.
        pub qr: MediaSource,
        #[content]
        pub scanner: String,
        pub scanner_avatar: MediaSource,
        /// The code can be saved to this phone's photos, for the NetEase
        /// app on it to scan from the album; whether this one was, and why
        /// it was not.
        pub saves_code: bool,
        pub code_saved: bool,
        #[content]
        pub save_error: String,
        /// Accounts saved on this device, for switching without signing in again.
        #[keyed(uid)]
        pub accounts: Vec<SavedAccount>,
        /// Number of accounts saved on this device.
        pub accounts_count: i64,
        /// Editing the signed-in account's profile.
        pub profile_edit_open: bool,
        pub profile_gender: i64,
        pub account_busy: bool,
        #[content]
        pub account_notice: String,
        /// Editing the currently open owned playlist.
        pub playlist_edit_open: bool,
        pub playlist_edit_busy: bool,
        #[content]
        pub playlist_edit_notice: String,

        /// The account's own and saved playlists.
        #[keyed(id)]
        pub mine: Vec<Playlist>,
        /// Of them: the songs the account likes, those it made, and those it
        /// saved from others.
        pub liked_list: Option<Playlist>,
        #[keyed(id)]
        pub created: Vec<Playlist>,
        pub has_created: bool,
        #[keyed(id)]
        pub collected: Vec<Playlist>,
        pub has_collected: bool,
        /// Albums the account saved.
        #[keyed(id)]
        pub collected_albums: Vec<Album>,
        pub has_collected_albums: bool,
        /// Local playlists kept on this device: the local liked list (`id == -1`)
        /// and user-created local playlists (`id <= -2`).
        pub local_liked_list: Option<Playlist>,
        #[keyed(id)]
        pub local_playlists: Vec<Playlist>,
        pub has_local_playlists: bool,
        /// The playlist the account's page opens straight into; 0 for none.
        pub default_playlist: i64,

        /// What shows over the page.
        pub detail: Detail,
        /// What shows over a full-screen overlay (such as phone search),
        /// kept apart from the page beneath it.
        pub overlay_detail: Detail,
        /// A full-screen overlay currently owns detail navigation over the pages.
        pub detail_overlay: bool,
        /// Incremented when navigating to an album or artist so the playing sheet collapses.
        pub detail_nav_tick: i64,
        /// Picker modal shown when tapping a multi-artist song to choose which artist to open.
        pub artist_picker_open: bool,
        #[keyed(id)]
        pub artist_picker_items: Vec<SongArtist>,
        /// An open album: its songs, what it says about itself, who sang it.
        pub album: Option<Album>,
        /// Scroll restore key (`"album:{id}"`), empty when no album is open.
        pub album_scroll_key: String,
        #[keyed(index)]
        pub album_songs: Vec<Song>,
        #[content]
        pub album_description: String,
        #[content]
        pub album_artist: String,
        /// When it came out, how many songs, which company.
        #[content]
        pub album_meta: String,
        pub album_loading: bool,
        /// The account has saved the open album.
        pub album_subscribed: bool,
        /// A save / unsave request for the open album is in flight.
        pub album_sub_busy: bool,
        /// The open album's comments modal is shown.
        pub album_comments_open: bool,
        #[keyed(id)]
        pub album_comments: Vec<Comment>,
        pub album_has_comments: bool,
        pub album_comments_total: i64,
        pub album_comments_loading: bool,
        /// More album comments can be loaded.
        pub album_comments_more: bool,
        /// An open singer: about them, their top songs and their albums.
        pub artist: Option<Artist>,
        /// Scroll restore key (`"artist:{id}"`), empty when no artist is open.
        pub artist_scroll_key: String,
        #[keyed(index)]
        pub artist_songs: Vec<Song>,
        #[keyed(id)]
        pub artist_albums: Vec<Album>,
        #[content]
        pub artist_description: String,
        pub artist_loading: bool,
        /// An open user: their profile, playlists and public listening rank.
        pub user: Option<User>,
        /// Scroll restore key (`"user:{id}"`), empty when no user is open.
        pub user_scroll_key: String,
        pub user_level: i64,
        #[content]
        pub user_follows: String,
        #[content]
        pub user_followeds: String,
        #[content]
        pub user_listen_songs: String,
        #[content]
        pub user_years: String,
        #[keyed(id)]
        pub user_created_playlists: Vec<Playlist>,
        pub user_has_created_playlists: bool,
        #[keyed(id)]
        pub user_subscribed_playlists: Vec<Playlist>,
        pub user_has_subscribed_playlists: bool,
        #[keyed(index)]
        pub user_top_songs: Vec<Song>,
        pub user_has_top_songs: bool,
        pub user_loading: bool,
        #[content]
        pub user_error: String,

        /// The playlist open in the main area, its songs and its description.
        pub opened: Option<Playlist>,
        /// Scroll restore key (`"playlist:{id}"`), empty when no playlist is open.
        pub opened_scroll_key: String,
        #[keyed(index)]
        pub opened_songs: Vec<Song>,
        #[content]
        pub opened_description: String,
        pub opened_loading: bool,
        /// More songs of the open playlist are still loading in the background.
        pub opened_more: bool,
        pub opened_loaded: i64,
        pub opened_total: i64,
        /// Who made the open playlist, and how many songs and plays it has.
        pub opened_owner_id: i64,
        #[content]
        pub opened_owner: String,
        pub opened_owner_avatar: MediaSource,
        #[content]
        pub opened_meta: String,
        pub opened_owned: bool,
        /// The open playlist is the one the account's page opens into.
        pub opened_is_default: bool,
        /// The current base detail is the default playlist pinned to the Library page.
        pub detail_default_library: bool,
        /// The engine has caught up with the shell being on the Library page.
        pub library_page_active: bool,
        /// The playing song appears in the open playlist (already loaded or in its track list).
        pub opened_has_current: bool,
        /// Row index of the playing song to scroll to in the open playlist.
        pub opened_locate_index: i64,
        /// Incremented on each locate request to drive `ScrollView(scroll_key:)`.
        pub opened_locate_tick: i64,
        /// A locate request is waiting for background playlist batches or final sorting.
        pub opened_locating: bool,
        /// How the songs of a playlist and of the local folders are ordered.
        pub order: SongOrder,
        /// The chosen song order is reversed.
        pub order_reversed: bool,
        /// Rows show how many times each song was played.
        pub show_plays: bool,

        /// The local library: its songs, the newest first, how long they
        /// play together, and the folders they are found in.
        #[keyed(id)]
        pub local: Vec<Song>,
        pub has_local: bool,
        pub local_count: i64,
        pub local_hours: i64,
        pub local_minutes: i64,
        #[keyed(key)]
        pub folders: Vec<Folder>,
        pub has_folders: bool,
        /// The folders are being read; how many of how many files to read
        /// have been read.
        pub scanning: bool,
        pub scan_done: i64,
        pub scan_total: i64,
        /// Local songs being matched with NetEase's, how many of how many.
        pub auto_matching: bool,
        pub match_done: i64,
        pub match_total: i64,
        /// A local song whose NetEase song is being chosen by hand, and the
        /// songs NetEase found for it.
        pub matching: Option<Song>,
        #[keyed(id)]
        pub match_candidates: Vec<Song>,
        pub match_loading: bool,
        pub has_match_candidates: bool,
        /// Where a phone looks for music: the app's folder in Files.
        #[content]
        pub phone_folder: String,

        /// What was played, the latest first.
        #[keyed(key)]
        pub history: Vec<Played>,
        pub has_history: bool,

        /// A song being added to one of the account's playlists, while the
        /// list of them shows; a playlist to delete, while that is asked.
        pub adding: Option<Song>,
        pub deleting: Option<Playlist>,
        /// A downloaded local audio file to delete, while confirmation is asked.
        pub delete_download_url: String,
        #[content]
        pub delete_download_title: String,
        pub delete_download_open: bool,
        /// A new playlist is being named.
        pub naming: bool,
        /// Whether the new playlist being named will be created locally.
        pub naming_local: bool,

        pub current: Option<Song>,
        /// The playing song's id, 0 without one, to mark its row in a list.
        pub current_id: i64,
        /// The account likes the playing song.
        pub current_liked: bool,
        /// What is played, in order, and the place of the playing song in it.
        #[keyed(index)]
        pub queue: Vec<Song>,
        pub queue_at: i64,
        pub mode: PlayMode,
        pub playing: bool,
        /// The song is being fetched before it can play.
        pub buffering: bool,
        /// Only a short preview: the song is for members.
        pub preview: bool,
        /// Whether a sleep timer (countdown or end-of-track) is active.
        pub sleep_timer_active: bool,
        /// Stop playback once the current track finishes instead of using a countdown.
        pub sleep_timer_end_of_track: bool,
        /// Configured countdown duration in minutes; 0 when inactive or in end-of-track mode.
        pub sleep_timer_minutes: i64,
        /// Remaining countdown (`M:SS` or `H:MM:SS`); empty when inactive or in end-of-track mode.
        #[content]
        pub sleep_timer_countdown: String,
        /// The account page's profile, once read.
        pub profile: Option<Profile>,
        /// Scroll restore key (`"account:{uid}"`), empty when signed out.
        pub account_scroll_key: String,
        /// The account's years of listening, the latest first.
        #[keyed(year)]
        pub listen_years: Vec<ListenYear>,
        pub has_listen_years: bool,
        /// What it listened to most, in `top_range`.
        #[keyed(id)]
        pub top_songs: Vec<Song>,
        pub has_top_songs: bool,
        pub top_range: TopRange,
        /// Its medals, the first of them, and how many it has.
        #[keyed(id)]
        pub medals: Vec<Medal>,
        pub has_medals: bool,
        pub medal_count: i64,
        /// The annual reports are offered at all.
        pub annual_report: bool,
        /// What closing the window does.
        pub on_close: CloseAction,
        /// A computer, where windows close and a status area can keep the
        /// application.
        pub desktop: bool,
        /// The annual report's page, shown when not empty; the file of the
        /// account's cookies it signs in with, on which domain, and how it
        /// is told it is in NetEase's app.
        #[content]
        pub report_url: String,
        #[content]
        pub cookie_file: String,
        #[content]
        pub cookie_domain: String,
        #[content]
        pub report_agent: String,
        /// The report's own close button, as a CSS selector.
        #[content]
        pub report_close: String,
        /// Document-start bridge shim so NetEase annual reports play HTML5
        /// audio instead of stalling on an absent native app JSBridge.
        #[content]
        pub report_init_script: String,
        /// The plugins' window is open.
        pub plugins_open: bool,
        /// The installed plugins, by name.
        #[keyed(id)]
        pub plugins: Vec<Plugin>,
        pub has_plugins: bool,
        /// Whether an enabled plugin offers a gain strategy or actions here.
        pub has_gain_plugins: bool,
        pub has_track_actions: bool,
        pub has_player_actions: bool,
        /// The exact song for an open action chooser, not a place in a list.
        pub plugin_action_song: Option<Song>,
        /// True for actions declared for the player, false for track menus.
        pub plugin_action_player: bool,
        /// Each opening gets a new token so obsolete controls cannot act on
        /// a subsequently opened song.
        pub plugin_action_token: i64,
        /// What the plugin market lists, once asked.
        #[keyed(id)]
        pub offers: Vec<Offer>,
        pub has_offers: bool,
        pub offers_loading: bool,
        /// The songs being downloaded, the first started first.
        #[keyed(id)]
        pub downloads: Vec<Download>,
        pub has_downloads: bool,
        /// The playing song is downloading, and how far it is, from 0 to 1.
        pub current_downloading: bool,
        pub current_download: f64,
        /// How the playing song is encoded, such as `FLAC · 921 kbps · 44.1
        /// kHz · 16 bit`; empty until it is known.
        #[content]
        pub format: String,
        /// The line being sung, its translation and the line after it, for
        /// the cover on a phone; empty without lyrics.
        #[content]
        pub lyric_now: String,
        /// How the words of `lyric_now` light up.
        #[content]
        pub lyric_now_path: String,
        #[content]
        pub lyric_now_ruby: String,
        #[content]
        pub lyric_now_translation: String,
        #[content]
        pub lyric_next: String,
        #[content]
        pub lyric_next_ruby: String,
        #[content]
        pub total: String,
        /// How far the song is, from 0 to 1.
        #[stream]
        pub progress: f64,
        #[stream]
        #[content]
        pub elapsed: String,
        /// Zero while the sung line lights up word by word; below zero when
        /// it is not timed by the word.
        #[stream]
        pub lyric_lit: f64,
        /// The second of the song the words were last set by.
        #[stream]
        pub lyric_clock: f64,
        /// When that was, in seconds since the Unix epoch; zero while the
        /// song stands still.
        #[stream]
        pub lyric_since: f64,
        /// Beat pulses for the playing cover, by strength.
        #[stream]
        pub cover_pulse_soft: i64,
        #[stream]
        pub cover_pulse: i64,
        #[stream]
        pub cover_pulse_strong: i64,
        /// Player volume as a percentage (0–100).
        pub volume: f64,
        #[keyed(key)]
        pub lyrics: Vec<LyricLine>,
        /// The sung line and those around it, for a TV to show large.
        #[keyed(key)]
        pub lyrics_near: Vec<LyricLine>,
        pub has_lyrics: bool,
        /// The key of the line being sung.
        pub line: i64,
        /// The key of the line the lyrics scroll to, the sung one, and a
        /// count that changes each time they should scroll there.
        pub scroll_to: i64,
        pub scroll_tick: i64,
        /// The lyrics are scrolled by hand: no line is blurred and they stay
        /// where they are, until three seconds after the scrolling, or until
        /// the music plays on.
        pub browsing: bool,

        /// Beside the playing cover: lyrics, comments or details.
        pub panel: Panel,
        /// On a phone, the panel shows in place of the cover.
        pub panel_open: bool,
        /// Comments and song information are offered in the player.
        pub comments_enabled: bool,
        pub details_enabled: bool,
        #[keyed(id)]
        pub comments: Vec<Comment>,
        pub comments_total: i64,
        pub comments_loading: bool,
        /// More comments can be loaded.
        pub comments_more: bool,
        pub details: Option<Details>,
        pub details_loading: bool,

        // Settings, kept on this computer.
        /// Match the loudness of songs for ordinary playback, off by default.
        pub loudness_enabled: bool,
        /// The selected audio_gain plugin id, or empty for built-in normalization.
        pub loudness_provider: String,
        /// The NetEase Cloud Music module; off, Enji plays local music only.
        pub netease: bool,
        /// Lyrics and covers looked up on NetEase for local songs without them.
        pub online_info: bool,
        /// What is listened to goes to the account's listening record on
        /// NetEase, as in its own apps.
        pub report_listening: bool,
        /// The heart mode joins the play modes.
        pub heart_mode: bool,
        /// Songs NetEase picks for the account play, with no end.
        pub fm: bool,
        /// That starts by itself with the app.
        pub fm_on_start: bool,
        /// Grows as it starts by itself: the playing page opens for it.
        pub fm_opened: i64,
        /// This is Android, whose tablets have a bar across the bottom.
        pub android: bool,
        /// This is Windows, whose icon buttons keep room around the icon
        /// and whose window buttons sit at the top trailing corner.
        pub windows: bool,
        /// This is Linux, whose window buttons sit at the top trailing corner.
        pub linux: bool,
        /// A USB DAC plays each song alone, at the song's own rate.
        pub usb_exclusive: bool,
        /// Whether this system can do that.
        pub usb_available: bool,
        /// A USB output is plugged in, while it is wanted.
        pub usb_plugged: bool,
        /// It is plugged in, and the song plays without it.
        pub usb_refused: bool,
        /// How the DAC plays right now; empty while the song is not on it.
        #[content]
        pub usb_format: String,
        /// Listening together shows beside the player.
        pub together: bool,
        /// Its window is open.
        pub together_open: bool,
        /// The room listened in; empty outside one.
        pub together_room: String,
        /// A room is being entered or left.
        pub together_busy: bool,
        /// The room cannot be reached for now.
        pub together_struggling: bool,
        #[keyed(id)]
        pub together_users: Vec<TogetherUser>,
        /// Nobody else is in the room yet.
        pub together_alone: bool,
        /// The link that invites someone to the room.
        pub together_link: String,
        pub quality: Quality,
        pub show_translation: bool,
        /// Readings above Japanese characters in lyrics.
        pub show_furigana: bool,
        /// Full-screen player lyric size preset.
        pub lyric_size: LyricSize,
        /// Full-screen player lyric horizontal alignment.
        pub lyric_align: LyricAlign,
        /// Derived font sizes and row padding for `lyric_size`.
        pub lyric_metrics: LyricMetrics,
        /// The playing song's cover, blurred, behind the whole window.
        pub backdrop: bool,
        /// Pointer-following highlight glow over album, playlist and playing covers.
        pub cover_glow: bool,
        /// Low performance mode: `Auto` follows `window.low_ram`, `Off`/`On` override it.
        pub low_power: LowPowerMode,
        /// The playing song's encoding under its name.
        pub show_format: bool,
        /// On a phone, the sung line under the cover.
        pub cover_lyrics: bool,
        /// Lines timed word by word light up word by word.
        pub word_lyrics: bool,
        /// The search page shows what is searched most on NetEase.
        pub hot_search: bool,
        /// The sung line floating over everything else on the screen.
        pub desktop_lyrics: bool,
        /// Clicks go through the desktop lyrics; unlocked, they can be moved.
        pub desktop_lyrics_locked: bool,
        /// This system shows desktop lyrics.
        pub desktop_lyrics_supported: bool,
        pub desktop_style_supported: bool,
        pub desktop_style: DesktopLyricStyle,
        /// Show "Proudly built with Bern" below the app version.
        pub bern_credit: bool,
        pub bern_link_supported: bool,
        /// Whether this platform can open GitHub links in an external browser.
        pub github_link_supported: bool,
        /// Whether this build exposes a local `SKILL.md` for external AI assistants.
        pub external_ai_available: bool,
        /// Automatically check for updates in the background at startup.
        pub auto_check_updates: bool,
        /// Checking for a newer version of Enji.
        pub update_checking: bool,
        /// A newer version is available (drives lightweight indicator in Settings/sidebar).
        pub update_available: bool,
        /// Numeric badge for sidebar navigation (`1` when an update is available, else `0`).
        pub update_badge: i64,
        /// A newer version was found and its modal is open.
        pub update_modal_open: bool,
        #[content]
        pub update_version: String,
        #[content]
        pub update_notes: String,
        #[content]
        pub update_url: String,
        /// Whether a downloadable package for this platform/arch was matched.
        pub update_can_download: bool,
        #[content]
        pub update_asset_name: String,
        pub update_asset_size: i64,
        /// Current update pipeline stage: "", "downloading", "verifying", "ready", "installing", "saved", "error".
        #[content]
        pub update_stage: String,
        pub update_progress: f64,
        pub update_downloaded_bytes: i64,
        #[content]
        pub update_progress_text: String,
        #[content]
        pub update_status_text: String,
        #[content]
        pub update_download_label: String,
        #[content]
        pub update_action_label: String,
        #[content]
        pub update_saved_path: String,
        /// On Windows, the sung line on a connected speaker with a screen.
        pub speaker_lyrics: bool,
        /// A phone: its playing page can show the sung line under the
        /// cover, and its desktop lyrics, with no pointer over them, unlock
        /// in Settings.
        pub phone: bool,
        pub appearance: Appearance,
        /// This build carries an embedded WebUI page.
        pub web_ui_available: bool,
        /// Send a Chinese `realIP` header with NetEase requests for overseas playback.
        pub real_ip_enabled: bool,
        /// Optional custom IPv4/IPv6 address for `realIP`; empty uses a random Chinese IP.
        #[content]
        pub real_ip: String,
        /// The embedded WebUI server is enabled by the user.
        pub web_ui_enabled: bool,
        /// Port configured by the user; empty or `0` lets the system pick a free port.
        #[content]
        pub web_ui_port: String,
        /// The embedded WebUI server is currently listening.
        pub web_ui_running: bool,
        #[content]
        pub web_ui_local_url: String,
        #[content]
        pub web_ui_lan_url: String,
        /// QR code image pointing at `web_ui_lan_url` (or local URL fallback).
        pub web_ui_qr: MediaSource,
        /// The host can hand `web_ui_local_url` to a local browser.
        pub web_ui_can_open: bool,
        #[content]
        pub web_ui_error: String,

        /// A short word that something went well, such as a welcome.
        #[content]
        pub notice: String,
        pub notice_key: i64,
        pub has_notice: bool,
        #[content]
        pub error: String,
        pub error_key: i64,
        pub has_error: bool,
        /// A folder was not added: it cannot be read here.
        pub folder_refused: bool,
        pub folder_refused_key: i64,
        /// Number of unplayed Play Next entries immediately after the current row.
        pub play_next_count: i64,

        // Mini player window (desktop platforms: macOS, Windows, Linux).
        /// Desktop platform supports the floating Mini window.
        pub mini_window_supported: bool,
        /// Whether the Mini window is currently open (not persisted across launches).
        pub mini_window: bool,
        /// Translucent acrylic/material backdrop on the Mini window (persisted).
        pub mini_window_blur: bool,
        /// Whether the Mini window magnetically snaps to screen and taskbar edges when dragged.
        pub mini_window_snap: bool,
        /// Appearance override for the Mini window (persisted).
        pub mini_window_theme: MiniWindowTheme,
        /// Lyric text effect for the Mini window main bar and top strip (persisted).
        pub mini_window_lyric_effect: DesktopLyricEffect,
        /// Inline volume strip expanded below the Mini main bar.
        pub mini_volume_open: bool,
        /// 10-row queue drawer expanded below the Mini main bar / volume strip.
        pub mini_playlist_open: bool,
        /// Incremented when opening the playlist drawer to scroll to the active row.
        pub mini_playlist_scroll_tick: i64,
        /// Dynamic logical height of the Mini window (`48` / `82` / `348` / `382`).
        pub mini_height: f64,
        /// Resolved Bern backdrop token (`"acrylic"` or `"solid"`).
        pub mini_backdrop: String,
        /// Resolved Bern appearance token (`"system"`, `"light"`, or `"dark"`).
        pub mini_appearance: String,
        /// Resolved Bern Text effect token (`"none"`, `"shadow"`, or `"outline"`).
        pub mini_lyric_effect_name: String,
        /// Lyric font size mapped from `desktop_style.primary_size` (`11.5..=15.5`).
        pub mini_lyric_size: f64,
        /// Lyric opacity mapped from `desktop_style.opacity` (`0.35..=1.0`).
        pub mini_lyric_opacity: f64,
        /// Current lyric line with fallback `lyric_now -> title -> "Enji Music"`.
        #[content]
        pub mini_lyric_text: String,
        /// Target scroll duration (seconds) for an overflowing Mini lyric line,
        /// derived from the active lyric line span (`2.5..=16.0`, fallback `8.0`).
        pub mini_lyric_duration: f64,
        /// Change key resetting the Mini lyric overflow marquee when the active
        /// song, lyric line index, or fallback text changes.
        #[content]
        pub mini_lyric_key: String,
        /// Compact rows backing the Mini window's 10-row queue drawer.
        #[keyed(index)]
        pub mini_queue: Vec<MiniQueueRow>,
        /// Whether the Mini window's queue has at least one track.
        pub mini_has_queue: bool,

        // Custom font family settings (empty string follows the system / app default).
        #[content]
        pub ui_font: String,
        #[content]
        pub lyric_font: String,
        #[content]
        pub track_font: String,
        /// System or custom font selection is supported on this platform.
        pub fonts_available: bool,
        #[keyed(family)]
        pub font_options: Vec<FontOption>,
        #[keyed(file)]
        pub custom_fonts: Vec<CustomFont>,
        pub has_custom_fonts: bool,

        // Runtime logs (lightweight invalidation metadata; entries are read via `#[queries]`).
        pub runtime_log_revision: i64,
        pub runtime_log_level: RuntimeLogLevel,

        // Keyboard shortcuts (persisted in `settings.json` under `"shortcuts"`).
        pub keys: KeyBindings,
        pub default_keys: KeyBindings,
        pub keys_changed: bool,
        pub global_shortcuts_supported: bool,
        pub global_shortcuts_enabled: bool,
        pub global_keys: GlobalKeyBindings,
        pub default_global_keys: GlobalKeyBindings,
        pub global_keys_changed: bool,
        pub shortcut_notice: Option<ShortcutNotice>,
        pub shortcut_notice_key: i64,
    }

    #[commands]
    pub trait Commands {
        /// Load the account's playlists again.
        fn refresh(&mut self) -> Result<(), CommandError>;
        /// Show a QR code to sign in with the NetEase Cloud Music app.
        fn sign_in(&mut self) -> Result<(), CommandError>;
        fn cancel_sign_in(&mut self) -> Result<(), CommandError>;
        /// Save the sign-in QR code to this phone's photos, for the NetEase
        /// app on it to scan from the album.
        fn save_sign_in_code(&mut self) -> Result<(), CommandError>;
        /// Forget the account on this computer.
        fn sign_out(&mut self) -> Result<(), CommandError>;
        /// Sign in to an additional NetEase account while keeping saved ones.
        fn add_account(&mut self) -> Result<(), CommandError>;
        /// Switch to another saved NetEase account.
        fn switch_account(&mut self, uid: i64) -> Result<(), CommandError>;
        /// Remove a saved NetEase account from this device.
        fn remove_account(&mut self, uid: i64) -> Result<(), CommandError>;
        /// Open the profile editor for the signed-in account.
        fn begin_edit_profile(&mut self) -> Result<(), CommandError>;
        fn cancel_edit_profile(&mut self) -> Result<(), CommandError>;
        /// Save the signed-in account's nickname, signature and gender.
        fn update_profile(&mut self, nickname: String, signature: String, gender: i64) -> Result<(), CommandError>;
        /// Upload a new avatar directly to NOS (preserving animated WebP/GIF).
        fn upload_avatar(&mut self, file: MediaSource) -> Result<(), CommandError>;
        /// Open the editor for the currently open owned playlist.
        fn begin_edit_playlist(&mut self) -> Result<(), CommandError>;
        fn cancel_edit_playlist(&mut self) -> Result<(), CommandError>;
        /// Update the currently open owned playlist's name and description.
        fn update_playlist_info(&mut self, name: String, description: String) -> Result<(), CommandError>;
        /// Upload a new cover for the currently open owned playlist directly to NOS.
        fn upload_playlist_cover(&mut self, file: MediaSource) -> Result<(), CommandError>;
        /// Open a playlist in the main area and load its songs.
        fn open_playlist(&mut self, id: i64) -> Result<(), CommandError>;
        /// Open a playlist shown as a card: its name and cover show at once,
        /// while its songs load.
        fn show_playlist(&mut self, list: Playlist) -> Result<(), CommandError>;
        /// Close everything opened over the page.
        fn close_playlist(&mut self) -> Result<(), CommandError>;
        /// Scroll the open playlist to the currently playing song (or queue the
        /// jump until its batch arrives).
        fn locate_current_in_playlist(&mut self) -> Result<(), CommandError>;
        fn open_album(&mut self, id: i64) -> Result<(), CommandError>;
        fn open_artist(&mut self, id: i64) -> Result<(), CommandError>;
        /// Save or unsave the currently open album.
        fn toggle_album_subscribe(&mut self) -> Result<(), CommandError>;
        /// Open the comments modal for the currently open album.
        fn open_album_comments(&mut self) -> Result<(), CommandError>;
        fn close_album_comments(&mut self) -> Result<(), CommandError>;
        /// Load the next page of comments for the currently open album.
        fn more_album_comments(&mut self) -> Result<(), CommandError>;
        /// Open the currently playing song's artist, or choose among multiple artists.
        fn open_current_artists(&mut self) -> Result<(), CommandError>;
        /// Open the details panel's artist, or choose among multiple artists.
        fn open_detail_artists(&mut self) -> Result<(), CommandError>;
        /// Choose an artist from the multi-artist picker and open their page.
        fn pick_artist(&mut self, id: i64) -> Result<(), CommandError>;
        fn close_artist_picker(&mut self) -> Result<(), CommandError>;
        fn open_user(&mut self, id: i64) -> Result<(), CommandError>;
        /// Close what was opened last, showing what was under it.
        fn back(&mut self) -> Result<(), CommandError>;
        /// Switch detail navigation between the pages and a full-screen
        /// overlay (such as phone search), keeping the page's detail stack
        /// intact beneath it.
        fn set_detail_overlay(&mut self, active: bool) -> Result<(), CommandError>;
        /// Add a folder's music to the local library.
        fn add_folder(&mut self, folder: MediaSource) -> Result<(), CommandError>;
        fn remove_folder(&mut self, key: i64) -> Result<(), CommandError>;
        /// Automatically scan device music folders (shared storage on Android, home directory on desktop).
        fn auto_scan_local(&mut self) -> Result<(), CommandError>;
        /// Read the local folders again.
        fn rescan(&mut self) -> Result<(), CommandError>;
        /// Choose by hand which NetEase song the local song at `index` of a
        /// list is.
        fn begin_matching(&mut self, source: Source, index: i64) -> Result<(), CommandError>;
        fn cancel_matching(&mut self) -> Result<(), CommandError>;
        /// Search NetEase with other words for the song being matched.
        fn search_matching(&mut self, text: String) -> Result<(), CommandError>;
        /// The song being matched is the NetEase song `id`.
        fn choose_match(&mut self, id: i64) -> Result<(), CommandError>;
        /// The song being matched is on NetEase under no song.
        fn unmatch(&mut self) -> Result<(), CommandError>;
        /// Play the song at `index` of a list after the playing one.
        fn play_next(&mut self, source: Source, index: i64) -> Result<(), CommandError>;
        /// Put the song at `index` of a list at the end of the queue.
        fn add_to_queue(&mut self, source: Source, index: i64) -> Result<(), CommandError>;
        fn remove_from_queue(&mut self, index: i64) -> Result<(), CommandError>;
        fn remove_history(&mut self, key: i64) -> Result<(), CommandError>;
        fn clear_history(&mut self) -> Result<(), CommandError>;
        /// Choose one of the account's playlists for the song at `index` of
        /// a list.
        fn choose_playlist(&mut self, source: Source, index: i64) -> Result<(), CommandError>;
        /// Choose one of the account's playlists for the currently playing song.
        fn choose_current_playlist(&mut self) -> Result<(), CommandError>;
        fn cancel_choosing(&mut self) -> Result<(), CommandError>;
        /// Add the song being chosen for to the playlist `id`.
        fn add_to_playlist(&mut self, id: i64) -> Result<(), CommandError>;
        /// Take the song at `index` out of the open playlist.
        fn remove_from_playlist(&mut self, index: i64) -> Result<(), CommandError>;
        /// Ask for a new playlist's name; `create_playlist` makes it.
        fn begin_naming(&mut self) -> Result<(), CommandError>;
        /// Ask for a new local playlist's name; `create_playlist` makes it.
        fn begin_naming_local(&mut self) -> Result<(), CommandError>;
        /// Choose whether the playlist being named will be created locally.
        fn set_naming_local(&mut self, local: bool) -> Result<(), CommandError>;
        fn cancel_naming(&mut self) -> Result<(), CommandError>;
        fn create_playlist(&mut self, name: String) -> Result<(), CommandError>;
        /// Ask before deleting the playlist `id`; `confirm_delete` deletes it.
        fn ask_delete_playlist(&mut self, id: i64) -> Result<(), CommandError>;
        fn confirm_delete(&mut self) -> Result<(), CommandError>;
        fn cancel_delete(&mut self) -> Result<(), CommandError>;
        /// Ask before deleting a downloaded local file; `confirm_delete_download` deletes it.
        fn ask_delete_download(&mut self, url: String, title: String) -> Result<(), CommandError>;
        fn confirm_delete_download(&mut self) -> Result<(), CommandError>;
        fn cancel_delete_download(&mut self) -> Result<(), CommandError>;
        /// Open the playlist `id` and play it from its first song.
        fn play_playlist(&mut self, id: i64) -> Result<(), CommandError>;
        fn set_netease(&mut self, on: bool) -> Result<(), CommandError>;
        fn set_online_info(&mut self, on: bool) -> Result<(), CommandError>;
        /// Play the song at `index` of a list, then the rest of the list.
        fn play(&mut self, source: Source, index: i64) -> Result<(), CommandError>;
        /// Pause, or play on.
        fn toggle(&mut self) -> Result<(), CommandError>;
        fn next_song(&mut self) -> Result<(), CommandError>;
        fn previous_song(&mut self) -> Result<(), CommandError>;
        /// Go to a point of the song, as a fraction of its length.
        fn seek(&mut self, progress: f64) -> Result<(), CommandError>;
        /// Go to where a lyric line is sung.
        fn seek_line(&mut self, key: i64) -> Result<(), CommandError>;
        /// Set the player volume as a percentage (0–100).
        fn set_volume(&mut self, volume: f64) -> Result<(), CommandError>;
        /// Apply loudness normalization starting with the next playback.
        fn set_loudness_enabled(&mut self, on: bool) -> Result<(), CommandError>;
        /// Select an enabled audio_gain plugin; the empty id selects built-in normalization.
        fn set_loudness_provider(&mut self, id: String) -> Result<(), CommandError>;
        /// No sound, or the volume from before again.
        fn toggle_mute(&mut self) -> Result<(), CommandError>;
        /// Like the playing song, or no longer; it needs an account.
        fn toggle_like(&mut self) -> Result<(), CommandError>;
        /// Play a list from a random song, shuffling.
        fn shuffle(&mut self, source: Source) -> Result<(), CommandError>;
        /// Play only songs from `source` matching `keyword` (or the full list when empty).
        fn play_filtered(&mut self, source: Source, keyword: String, shuffle: bool) -> Result<(), CommandError>;
        /// The lyrics are being scrolled by hand, or no longer.
        fn browse_lyrics(&mut self, active: bool) -> Result<(), CommandError>;
        /// Play the song at `index` of the queue.
        fn play_queued(&mut self, index: i64) -> Result<(), CommandError>;
        /// Repeat all, repeat one, shuffle, and round again.
        fn next_mode(&mut self) -> Result<(), CommandError>;
        /// Show `panel` beside the cover; shown already, the lyrics again.
        fn show_panel(&mut self, panel: Panel) -> Result<(), CommandError>;
        /// On a phone: show `panel` in place of the cover; shown already, the
        /// cover again.
        fn toggle_panel(&mut self, panel: Panel) -> Result<(), CommandError>;
        fn set_comments_enabled(&mut self, on: bool) -> Result<(), CommandError>;
        fn set_details_enabled(&mut self, on: bool) -> Result<(), CommandError>;
        /// The next page of comments.
        fn more_comments(&mut self) -> Result<(), CommandError>;
        fn set_quality(&mut self, quality: Quality) -> Result<(), CommandError>;
        /// Order the songs of the open playlist and of the local folders.
        fn set_order(&mut self, order: SongOrder) -> Result<(), CommandError>;
        fn set_order_reversed(&mut self, reversed: bool) -> Result<(), CommandError>;
        fn set_show_plays(&mut self, shown: bool) -> Result<(), CommandError>;
        /// Send what is listened to to the account's listening record on NetEase, or stop.
        fn set_report_listening(&mut self, on: bool) -> Result<(), CommandError>;
        /// Show listening together beside the player, or leave it and hide it.
        fn set_usb_exclusive(&mut self, on: bool) -> Result<(), CommandError>;
        fn play_fm(&mut self) -> Result<(), CommandError>;
        fn fm_dislike(&mut self) -> Result<(), CommandError>;
        /// Mark the currently playing NetEase song as disliked (trash) and skip.
        fn dislike_current(&mut self) -> Result<(), CommandError>;
        fn set_fm_on_start(&mut self, on: bool) -> Result<(), CommandError>;
        fn set_together(&mut self, on: bool) -> Result<(), CommandError>;
        fn open_together(&mut self) -> Result<(), CommandError>;
        fn close_together(&mut self) -> Result<(), CommandError>;
        /// Start a room with what plays now, or go back to the account's room.
        fn create_together(&mut self) -> Result<(), CommandError>;
        /// Join the room of an invitation link from NetEase.
        fn join_together(&mut self, link: String) -> Result<(), CommandError>;
        fn leave_together(&mut self) -> Result<(), CommandError>;
        fn copy_together_link(&mut self) -> Result<(), CommandError>;
        /// Let the play modes include NetEase's heart mode, or not.
        fn set_heart_mode(&mut self, on: bool) -> Result<(), CommandError>;
        /// The playlist the account's page opens straight into; 0 for none.
        fn set_default_playlist(&mut self, id: i64) -> Result<(), CommandError>;
        /// Another page was chosen: close what was open over the page; on
        /// the account's page (`library`), open its playlist, if it has one.
        fn page_changed(&mut self, library: bool) -> Result<(), CommandError>;
        fn set_show_translation(&mut self, shown: bool) -> Result<(), CommandError>;
        fn set_show_furigana(&mut self, shown: bool) -> Result<(), CommandError>;
        fn set_lyric_size(&mut self, size: LyricSize) -> Result<(), CommandError>;
        fn step_lyric_size(&mut self, larger: bool) -> Result<(), CommandError>;
        fn set_lyric_align(&mut self, align: LyricAlign) -> Result<(), CommandError>;
        fn set_backdrop(&mut self, shown: bool) -> Result<(), CommandError>;
        fn set_cover_glow(&mut self, shown: bool) -> Result<(), CommandError>;
        fn set_low_power(&mut self, enabled: bool) -> Result<(), CommandError>;
        fn set_show_format(&mut self, shown: bool) -> Result<(), CommandError>;
        /// Download the song at `index` of a list from NetEase: the full
        /// song, tagged, with its lyrics beside it.
        fn download(&mut self, source: Source, index: i64) -> Result<(), CommandError>;
        /// Download the playing song.
        fn download_current(&mut self) -> Result<(), CommandError>;
        /// Turn an installed plugin on or off.
        fn set_plugin_enabled(&mut self, id: String, on: bool) -> Result<(), CommandError>;
        /// Set a declared preference, addressed by both plugin and setting id.
        fn set_plugin_bool(&mut self, plugin: String, id: String, value: bool) -> Result<(), CommandError>;
        /// Map a slider position in 0..=1 into the plugin's declared numeric range.
        fn set_plugin_number_position(&mut self, plugin: String, id: String, position: f64) -> Result<(), CommandError>;
        fn set_plugin_choice(&mut self, plugin: String, id: String, value: String) -> Result<(), CommandError>;
        /// Open actions for the supplied song snapshot, even if playback or its list changes.
        fn open_plugin_actions(&mut self, song: Song, player: bool) -> Result<(), CommandError>;
        fn close_plugin_actions(&mut self, token: i64) -> Result<(), CommandError>;
        /// Run only an action for this chooser's token and context, on its captured song.
        fn run_plugin_action(&mut self, plugin: String, id: String, token: i64) -> Result<(), CommandError>;
        fn remove_plugin(&mut self, id: String) -> Result<(), CommandError>;
        /// Show what NetEase says of the account.
        fn open_account(&mut self) -> Result<(), CommandError>;
        /// Rank what the account listened to over `range`.
        fn set_top_range(&mut self, range: TopRange) -> Result<(), CommandError>;
        /// Quit when the window closes, or stay in the status area.
        fn set_on_close(&mut self, action: CloseAction) -> Result<(), CommandError>;
        /// Offer the annual listening reports, or not.
        fn set_annual_report(&mut self, on: bool) -> Result<(), CommandError>;
        /// Show NetEase's annual listening report of the account for `year`.
        fn open_report(&mut self, year: i64) -> Result<(), CommandError>;
        fn close_report(&mut self) -> Result<(), CommandError>;
        /// Show the installed plugins and what the market lists.
        fn open_plugins(&mut self) -> Result<(), CommandError>;
        fn close_plugins(&mut self) -> Result<(), CommandError>;
        /// Ask the plugin market what it lists.
        fn load_offers(&mut self) -> Result<(), CommandError>;
        /// Install, or update, a plugin the market lists.
        fn install_plugin(&mut self, id: String) -> Result<(), CommandError>;
        /// Install a plugin from a `.enj` package.
        fn import_plugin(&mut self, file: MediaSource) -> Result<(), CommandError>;
        fn set_cover_lyrics(&mut self, shown: bool) -> Result<(), CommandError>;
        fn set_word_lyrics(&mut self, on: bool) -> Result<(), CommandError>;
        fn set_hot_search(&mut self, on: bool) -> Result<(), CommandError>;
        fn set_desktop_lyrics(&mut self, shown: bool) -> Result<(), CommandError>;
        fn set_desktop_lyrics_locked(&mut self, locked: bool) -> Result<(), CommandError>;
        fn set_desktop_lyric_value(&mut self, field: DesktopLyricValue, value: f64) -> Result<(), CommandError>;
        fn set_desktop_lyric_color(&mut self, primary: bool, rgb: i64) -> Result<(), CommandError>;
        fn set_desktop_lyric_effect(&mut self, effect: DesktopLyricEffect) -> Result<(), CommandError>;
        fn set_bern_credit(&mut self, on: bool) -> Result<(), CommandError>;
        fn open_bern_homepage(&mut self) -> Result<(), CommandError>;
        fn set_auto_check_updates(&mut self, enabled: bool) -> Result<(), CommandError>;
        /// Check mirror / GitHub releases for a newer version of Enji.
        fn check_update(&mut self) -> Result<(), CommandError>;
        fn open_update_modal(&mut self) -> Result<(), CommandError>;
        fn dismiss_update_modal(&mut self) -> Result<(), CommandError>;
        fn start_update_download(&mut self) -> Result<(), CommandError>;
        fn cancel_update_download(&mut self) -> Result<(), CommandError>;
        fn apply_downloaded_update(&mut self) -> Result<(), CommandError>;
        fn open_update_release(&mut self) -> Result<(), CommandError>;
        fn open_github_repo(&mut self) -> Result<(), CommandError>;
        /// Copy a localized prompt pointing external AI assistants to this build's `SKILL.md`.
        fn copy_external_ai_prompt(&mut self) -> Result<(), CommandError>;
        fn set_speaker_lyrics(&mut self, shown: bool) -> Result<(), CommandError>;
        fn set_appearance(&mut self, appearance: Appearance) -> Result<(), CommandError>;
        fn set_real_ip_enabled(&mut self, enabled: bool) -> Result<(), CommandError>;
        fn set_real_ip(&mut self, ip: String) -> Result<(), CommandError>;
        fn set_web_ui_enabled(&mut self, enabled: bool) -> Result<(), CommandError>;
        fn set_web_ui_port(&mut self, port: String) -> Result<(), CommandError>;
        fn open_web_ui(&mut self) -> Result<(), CommandError>;
        fn copy_web_ui_url(&mut self, url: String) -> Result<(), CommandError>;
        /// Copy a song name, artist name, lyric line, or lyric translation to the clipboard.
        fn copy_text(&mut self, kind: CopyKind, text: String) -> Result<(), CommandError>;
        fn dismiss_error(&mut self) -> Result<(), CommandError>;
        /// The songs a module lists under `source`, so the commands that
        /// take a song by its place in a list find it: today's songs, what
        /// a search found.
        fn set_songs(&mut self, source: Source, songs: Vec<Song>) -> Result<(), CommandError>;
        /// Show `message` as a failure, as the core shows its own; for the
        /// modules.
        fn show_error(&mut self, message: String) -> Result<(), CommandError>;
        /// Remove only pending Play Next requests, keeping the current track.
        fn clear_play_next(&mut self) -> Result<(), CommandError>;
        /// Raise or lower the player volume by five percentage points.
        fn step_volume(&mut self, up: bool) -> Result<(), CommandError>;
        /// Enter Mini window mode: open `"mini"` first, then close `"main"`.
        fn enter_mini_window(&mut self) -> Result<(), CommandError>;
        /// Settings switch: open `"mini"` without closing `"main"`, or close `"mini"`.
        fn set_mini_window(&mut self, shown: bool) -> Result<(), CommandError>;
        /// Toggle Mini window: restore main if open, otherwise enter Mini mode.
        fn toggle_mini_window(&mut self) -> Result<(), CommandError>;
        /// Restore main window from Mini window: open `"main"`, then close `"mini"`.
        fn restore_from_mini(&mut self) -> Result<(), CommandError>;
        /// Close only `"mini"` (platform close policy applies if `"main"` is closed).
        fn close_mini_window(&mut self) -> Result<(), CommandError>;
        /// Expand or collapse the Mini window's inline volume strip.
        fn toggle_mini_volume(&mut self) -> Result<(), CommandError>;
        /// Expand or collapse the Mini window's 10-row queue drawer.
        fn toggle_mini_playlist(&mut self) -> Result<(), CommandError>;
        /// Toggle translucent backdrop on the Mini window.
        fn set_mini_window_blur(&mut self, on: bool) -> Result<(), CommandError>;
        /// Toggle magnetic edge snapping on the Mini window.
        fn set_mini_window_snap(&mut self, on: bool) -> Result<(), CommandError>;
        /// Change the Mini window appearance override.
        fn set_mini_window_theme(&mut self, theme: MiniWindowTheme) -> Result<(), CommandError>;
        /// Change the Mini window lyric text effect.
        fn set_mini_window_lyric_effect(&mut self, effect: DesktopLyricEffect) -> Result<(), CommandError>;
        /// Set the global interface font family (empty string follows system default).
        fn set_ui_font(&mut self, family: String) -> Result<(), CommandError>;
        /// Set the lyrics font family (empty string follows interface/system default).
        fn set_lyric_font(&mut self, family: String) -> Result<(), CommandError>;
        /// Set the track title and artist font family (empty string follows interface/system default).
        fn set_track_font(&mut self, family: String) -> Result<(), CommandError>;
        /// Import a `.ttf`, `.otf`, or `.ttc` font file into the app's fonts directory.
        fn import_font(&mut self, file: MediaSource) -> Result<(), CommandError>;
        /// Remove an imported custom font file and reset any slot using its family.
        fn remove_custom_font(&mut self, file: String) -> Result<(), CommandError>;
        /// Start a sleep timer countdown for `minutes` minutes (1..=480).
        fn set_sleep_timer(&mut self, minutes: i64) -> Result<(), CommandError>;
        /// Parse a custom sleep timer duration in minutes (1..=480) and start the countdown.
        fn set_sleep_timer_custom(&mut self, text: String) -> Result<(), CommandError>;
        /// Pause playback when the currently playing track finishes.
        fn set_sleep_timer_end_of_track(&mut self) -> Result<(), CommandError>;
        /// Cancel any active sleep timer.
        fn clear_sleep_timer(&mut self) -> Result<(), CommandError>;
        /// Lazily enumerate system-installed fonts when font settings are opened.
        fn ensure_fonts(&mut self) -> Result<(), CommandError>;
        /// Lazily load (and optionally scan) the local music library when needed.
        fn ensure_local(&mut self, scan: bool) -> Result<(), CommandError>;
        /// Lazily load play history when the history page is opened.
        fn ensure_history(&mut self) -> Result<(), CommandError>;
        /// Lazily load deferred lyrics and panel data for a restored track.
        fn ensure_lyrics(&mut self) -> Result<(), CommandError>;
        /// Lazily prefetch upcoming queue covers when a queue popover opens.
        fn ensure_queue_covers(&mut self) -> Result<(), CommandError>;
        /// Lazily verify and synchronize the saved NetEase account session.
        fn ensure_online(&mut self) -> Result<(), CommandError>;
        /// Lazily fetch the signed-in account's playlists when the library page opens.
        fn ensure_playlists(&mut self) -> Result<(), CommandError>;
        /// Change the minimum runtime log capture level without restarting.
        fn set_runtime_log_level(&mut self, level: RuntimeLogLevel) -> Result<(), CommandError>;
        /// Clear buffered runtime log entries in memory.
        fn clear_runtime_logs(&mut self) -> Result<(), CommandError>;
        /// Copy filtered runtime log lines to the clipboard.
        fn copy_runtime_logs(&mut self, level: RuntimeLogLevel, keyword: String, limit: i64) -> Result<(), CommandError>;
        /// Copy a single formatted runtime log line to the clipboard.
        fn copy_runtime_log_line(&mut self, line: String) -> Result<(), CommandError>;
        /// Export filtered runtime log lines to the chosen file path or URL.
        fn export_runtime_logs(&mut self, target: String, level: RuntimeLogLevel, keyword: String, limit: i64) -> Result<(), CommandError>;
        /// Bind `action` to `keys` (as Bern writes shortcuts, empty for none).
        #[errors("invalid_shortcut")]
        fn set_shortcut(&mut self, action: KeyAction, keys: String) -> Result<(), CommandError>;
        /// Restore `action`'s shortcut to its default.
        fn reset_shortcut(&mut self, action: KeyAction) -> Result<(), CommandError>;
        /// Restore every shortcut to its default.
        fn reset_shortcuts(&mut self) -> Result<(), CommandError>;
        /// Enable or disable system-wide global keyboard shortcuts.
        fn set_global_shortcuts_enabled(&mut self, enabled: bool) -> Result<(), CommandError>;
        /// Bind global `action` to `keys` (must contain a modifier; empty for none).
        #[errors("invalid_shortcut")]
        fn set_global_shortcut(&mut self, action: GlobalKeyAction, keys: String) -> Result<(), CommandError>;
        /// Restore global `action`'s shortcut to its default.
        fn reset_global_shortcut(&mut self, action: GlobalKeyAction) -> Result<(), CommandError>;
        /// Restore every global shortcut to its default.
        fn reset_global_shortcuts(&mut self) -> Result<(), CommandError>;
    }

    #[queries]
    pub trait Queries {
        /// Read buffered runtime logs filtered by minimum level and keyword.
        #[reads(runtime_log_revision, runtime_log_level)]
        fn runtime_logs(
            &self,
            level: RuntimeLogLevel,
            keyword: String,
            limit: i64,
            answer: Answer<RuntimeLogSnapshot>,
        );
        /// Filter the currently opened playlist songs without renumbering `Song.index`.
        #[reads(opened_songs)]
        fn filter_playlist(&self, keyword: String, answer: Answer<FilteredSongs>);
        /// Filter local library songs (including matching folder names) without renumbering `Song.index`.
        #[reads(local, folders)]
        fn filter_local(&self, keyword: String, answer: Answer<FilteredSongs>);
        /// Filter play history entries without renumbering `Played.key`.
        #[reads(history)]
        fn filter_history(&self, keyword: String, answer: Answer<FilteredHistory>);
        /// Filter the playback queue without renumbering `Song.index`.
        #[reads(queue)]
        fn filter_queue(&self, keyword: String, answer: Answer<FilteredSongs>);
        /// Filter Mini window queue rows (matching full `Song` metadata when available).
        #[reads(mini_queue, queue)]
        fn filter_mini_queue(&self, keyword: String, answer: Answer<FilteredMiniQueue>);
        /// Filter library playlists and saved albums.
        #[reads(liked_list, created, collected, collected_albums, local_liked_list, local_playlists)]
        fn filter_library(&self, keyword: String, answer: Answer<FilteredLibrary>);
        /// Filter local playlists and owned cloud playlists for the playlist chooser.
        #[reads(local_liked_list, local_playlists, mine)]
        fn filter_playlist_chooser(&self, keyword: String, answer: Answer<FilteredChooser>);
        /// Filter the opened artist's top songs and albums.
        #[reads(artist_songs, artist_albums)]
        fn filter_artist(&self, keyword: String, answer: Answer<FilteredArtist>);
        /// Filter the opened user's playlists and top songs.
        #[reads(user_created_playlists, user_subscribed_playlists, user_top_songs)]
        fn filter_user(&self, keyword: String, answer: Answer<FilteredUser>);
        /// Filter selectable font options and imported custom fonts.
        #[reads(font_options, custom_fonts)]
        fn filter_fonts(&self, keyword: String, answer: Answer<FilteredFonts>);
        /// Filter installed plugins and plugin market offers.
        #[reads(plugins, offers)]
        fn filter_plugins(&self, keyword: String, answer: Answer<FilteredPlugins>);
    }

    #[events]
    pub trait Events {
        /// An account signed in, or out.
        fn account_changed(&self, signed_in: bool);
        /// NetEase was switched on or off.
        fn netease_changed(&self, on: bool);
        /// The list of what is searched most was switched on or off.
        fn hot_search_changed(&self, on: bool);
    }
}
