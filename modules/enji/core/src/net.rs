//! The worker: a thread with its own async runtime that talks to NetEase,
//! keeps the play queue and drives the audio thread. It is the only one
//! that writes the shared state; each change wakes the engine, which copies
//! it for the interface.

mod accounts;
mod annual_report;
mod desktop_style;
mod fonts;
mod normalization;
mod playlist;
mod plugin_api;
mod up_next;

pub use desktop_style::Edit as DesktopEdit;
const BERN_HOMEPAGE: &str = "https://bern.aimes-soft.com";
const DEFAULT_WEB_UI_PORT: &str = "8787";
const MAIN_WINDOW_ID: &str = "main";
const MINI_WINDOW_ID: &str = "mini";
const MINI_BAR_HEIGHT: f64 = 48.0;
const MINI_VOLUME_HEIGHT: f64 = 34.0;
const MINI_PLAYLIST_HEIGHT: f64 = 300.0;
const MINI_OPEN_GRACE: Duration = Duration::from_millis(800);
const MIN_SLEEP_TIMER_MINUTES: i64 = 1;
const MAX_SLEEP_TIMER_MINUTES: i64 = 480;

use normalization::{Normalization, SourceLevel};
use crate::{
    audio::{self, loudness, Audio, Stream},
    convert, downloads, keys,
    listens,
    local, lyrics, plugins, resume,
    shuffle::Shuffle,
    song_cache,
    state_sync::{self, SharedState},
    store, together, update,
};
use bern::{media::MediaSource, wake::Waker};
use enji_kit::{list, renumbered};
use enji_protocol::enji::{
    Album, Appearance, CloseAction, CopyKind, CustomFont, DesktopLyricEffect, Detail, Download,
    Folder, GlobalKeyAction, KeyAction, ListenYear, Login, LowPowerMode, LyricAlign, LyricLine,
    LyricMetrics, LyricSize, Medal, MiniQueueRow, MiniWindowTheme, Offer, Panel, PlayMode, Played,
    Playlist, Plugin, Profile, Quality, RuntimeLogLevel, ShortcutNotice, Song, SongArtist, SongOrder,
    Source, State, TogetherUser, TopRange, User,
};
use ncm_api_rs::{ApiClient, ApiResponse, CryptoType, NcmError, RequestOption, util::config::choose_user_agent};
use rand::Rng;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle};

pub enum Job {
    Refresh,
    SignIn,
    CancelSignIn,
    /// Save the sign-in code to the phone's photos.
    SaveCode,
    SignOut,
    AddAccount,
    SwitchAccount(i64),
    RemoveAccount(i64),
    BeginEditProfile,
    CancelEditProfile,
    UpdateProfile { nickname: String, signature: String, gender: i64 },
    UploadAvatar(String),
    BeginEditPlaylist,
    CancelEditPlaylist,
    UpdatePlaylistInfo { id: i64, name: String, description: String },
    UploadPlaylistCover(String),
    Open(i64),
    /// Open a playlist shown as a card, its name and cover known.
    Show(Playlist),
    Close,
    LocateCurrentInPlaylist,
    Play(Source, usize),
    Toggle,
    Next,
    Previous,
    Seek(f64),
    SeekLine(i64),
    Volume(f64),
    StepVolume(bool),
    ToggleMute,
    Browse(bool),
    PlayQueued(usize),
    NextMode,
    ShowPanel(Panel),
    TogglePanel(Panel),
    MoreComments,
    SetCommentsEnabled(bool),
    SetDetailsEnabled(bool),
    CommentsLoaded { song: i64, generation: u64, page: u32, result: Result<Value, String> },
    DetailsLoaded {
        song: i64,
        generation: u64,
        album: Value,
        artist: Value,
        album_id: i64,
        artist_id: i64,
        song_artists: Vec<SongArtist>,
        song_artists_text: String,
    },
    SetQuality(Quality),
    SetOrder(SongOrder),
    SetOrderReversed(bool),
    SetShowPlays(bool),
    SetReportListening(bool),
    SetHeartMode(bool),
    SetTogether(bool),
    SetUsbExclusive(bool),
    SetWordLyrics(bool),
    SetFurigana(bool),
    SetHotSearch(bool),
    PlayFm,
    FmSongs(Vec<Song>),
    FmDislike,
    DislikeCurrent,
    SetFmOnStart(bool),
    SetTogetherOpen(bool),
    CreateTogether,
    JoinTogether(String),
    LeaveTogether,
    CopyTogetherLink,
    /// The account is in this room: `fresh` when it was just created, for
    /// what plays here to become its list.
    TogetherEntered { info: Value, inviter: i64, fresh: bool },
    /// The account is in no room, or entering one failed with this.
    TogetherNotEntered(Option<String>),
    /// The room's state read, or the code it failed with.
    TogetherRead(Result<Value, i64>),
    /// Who is in the room; `None` when it is over.
    TogetherMembers(Option<Value>),
    TogetherHeartbeat(Value),
    /// The songs of the room's list, with the command that came with them.
    TogetherList { songs: Vec<Song>, command: Option<together::Command>, received: i64 },
    /// A song the room plays that is not in the queue.
    TogetherSong { song: Option<Song>, command: together::Command, received: i64 },
    /// What the heart mode plays next, as NetEase picked it.
    HeartSongs(Vec<Song>),
    /// NetEase took the listening reports on their way, or not.
    Reported(bool),
    SetDefaultPlaylist(i64),
    PageChanged(bool),
    SetTranslation(bool),
    SetLyricSize(LyricSize),
    StepLyricSize(bool),
    SetLyricAlign(LyricAlign),
    SetBackdrop(bool),
    SetCoverGlow(bool),
    SetLowPower(bool),
    SetShowFormat(bool),
    SetCoverLyrics(bool),
    SetDesktopLyrics(bool),
    SetDesktopLyricsLocked(bool),
    EditDesktopStyle(DesktopEdit),
    EnterMiniWindow,
    SetMiniWindow(bool),
    ToggleMiniWindow,
    RestoreFromMini,
    CloseMiniWindow,
    ToggleMiniVolume,
    ToggleMiniPlaylist,
    SetMiniWindowBlur(bool),
    SetMiniWindowSnap(bool),
    SetMiniWindowTheme(MiniWindowTheme),
    SetMiniWindowLyricEffect(DesktopLyricEffect),
    SetBernCredit(bool),
    OpenBernHomepage,
    SetAutoCheckUpdates(bool),
    CheckUpdate,
    UpdateChecked {
        silent: bool,
        result: Result<update::Release, String>,
    },
    OpenUpdateModal,
    DismissUpdateModal,
    StartUpdateDownload,
    CancelUpdateDownload,
    UpdateDownloadProgress {
        generation: u64,
        downloaded: u64,
        total: u64,
    },
    UpdateDownloadVerifying {
        generation: u64,
    },
    UpdateDownloadFinished {
        generation: u64,
        result: Result<PathBuf, String>,
    },
    ApplyDownloadedUpdate,
    UpdateApplied(Result<update::installer::ApplyOutcome, String>),
    OpenUpdateRelease,
    OpenGithubRepo,
    CopyExternalAiPrompt,
    SetSpeakerLyrics(bool),
    Download(Source, usize),
    DownloadCurrent,
    DownloadProgress { id: i64, progress: f64 },
    Downloaded { song: Song, path: PathBuf },
    /// The playing song's cover, read for the system's now playing.
    NowArtwork { token: u64, bytes: Arc<Vec<u8>> },
    SetLoudnessEnabled(bool),
    SetLoudnessProvider(String),
    SetPluginBool(String, String, bool),
    SetPluginNumberPosition(String, String, f64),
    SetPluginChoice(String, String, String),
    OpenPluginActions(Song, bool),
    ClosePluginActions(i64),
    RunPluginAction(String, String, i64),
    SetPluginEnabled(String, bool),
    RemovePlugin(String),
    OpenAccount,
    SetAnnualReport(bool),
    SetOnClose(CloseAction),
    /// What NetEase says of the account.
    ProfileRead(Box<AccountRead>),
    SetTopRange(TopRange),
    OpenReport(i64),
    CloseReport,
    /// The address of the latest annual report.
    SetPluginsOpen(bool),
    LoadOffers,
    Offers(Vec<plugins::Listing>, Option<String>),
    InstallPlugin(String),
    ImportPlugin(String),
    /// A plugin package was unpacked, or why it was not.
    PluginInstalled(Result<plugins::Pack, String>),
    /// Background fetch of the AV3A normative data files finished.
    Av3aAssetsReady(Result<(), String>),
    DownloadFailed { id: i64, message: String },
    SetAppearance(Appearance),
    SetRealIpEnabled(bool),
    SetRealIp(String),
    SetWebUiEnabled(bool),
    SetWebUiPort(String),
    OpenWebUi,
    CopyWebUiUrl(String),
    CopyText(CopyKind, String),
    CopyRuntimeLogs { level: RuntimeLogLevel, keyword: String, limit: i64 },
    CopyRuntimeLogLine(String),
    ExportRuntimeLogs { target: String, level: RuntimeLogLevel, keyword: String, limit: i64 },
    SetShortcut(KeyAction, String),
    ResetShortcut(KeyAction),
    ResetShortcuts,
    SetGlobalShortcutsEnabled(bool),
    SetGlobalShortcut(GlobalKeyAction, String),
    ResetGlobalShortcut(GlobalKeyAction),
    ResetGlobalShortcuts,
    TriggerGlobalShortcut(GlobalKeyAction),
    ToggleLike,
    Shuffle(Source),
    PlayFiltered(Source, String, bool),
    OpenAlbum(i64),
    OpenArtist(i64),
    ToggleAlbumSubscribe,
    AlbumSubFinished { id: i64, generation: u64, want: bool, ok: bool, message: Option<String> },
    OpenAlbumComments,
    CloseAlbumComments,
    MoreAlbumComments,
    AlbumCommentsLoaded { album: i64, generation: u64, page: u32, result: Result<Value, String> },
    OpenCurrentArtists,
    OpenDetailArtists,
    PickArtist(i64),
    CloseArtistPicker,
    OpenUser(i64),
    Back,
    SetDetailOverlay(bool),
    Liked(Vec<i64>),
    DismissError,
    AddFolder(String),
    BeginMatching(Source, usize),
    CancelMatching,
    SearchMatching(String),
    ChooseMatch(i64),
    Unmatch,
    /// A local file matched with NetEase in the background: `None` when the
    /// search failed, to be tried again; `Some(None)` when nothing matched.
    Matched { url: String, found: Option<Option<Found>> },
    MatchingDone,
    /// A folder that cannot be read here was not added.
    RefuseFolder,
    Naming(bool),
    BeginNamingLocal,
    SetNamingLocal(bool),
    LocalPlaylistCoverSaved { id: i64, result: Result<String, String> },
    RemoveFolder(usize),
    AutoScanLocal,
    Rescan,
    PlayNext(Source, usize),
    AddToQueue(Source, usize),
    RemoveFromQueue(usize),
    ClearPlayNext,
    RemoveHistory(usize),
    ClearHistory,
    ChoosePlaylist(Source, usize),
    ChooseCurrentPlaylist,
    CancelChoosing,
    AddToPlaylist(i64),
    RemoveFromPlaylist(usize),
    CreatePlaylist(String),
    AskDelete(i64),
    ConfirmDelete,
    CancelDelete,
    AskDeleteDownload { url: String, title: String },
    ConfirmDeleteDownload,
    CancelDeleteDownload,
    PlayPlaylist(i64),
    /// The songs a module lists under a source.
    SetSongs(Source, Vec<Song>),
    /// A module's failure, said to the person.
    Fail(String),
    SetNetease(bool),
    SetOnlineInfo(bool),
    SetUiFont(String),
    SetLyricFont(String),
    SetTrackFont(String),
    ImportFont(String),
    FontImported(Result<CustomFont, String>),
    RemoveCustomFont(String),
    SetSleepTimer(i64),
    SetSleepTimerCustom(String),
    SetSleepTimerEndOfTrack,
    ClearSleepTimer,
    EnsureFonts,
    SystemFontsLoaded { available: bool, fonts: Vec<String> },
    EnsureLocal(bool),
    EnsureHistory,
    EnsureLyrics,
    EnsureQueueCovers,
    EnsureOnline,
    EnsurePlaylists,
    // Results of the worker's own tasks.
    /// Files a scan has read so far, and how many of how many.
    ScanRead { tracks: Vec<local::Track>, done: usize, total: usize },
    Scanned(local::Library),
    /// The full picture of the playing local file.
    Artwork { token: u64, path: PathBuf },
    /// The open playlist's songs arrived.
    Opened(i64),
    /// The open playlist was restored from disk cache while `outline()` validates it.
    PlaylistCached { id: i64, generation: u64, entry: Box<playlist::CachedPlaylist> },
    /// Playlist metadata from `outline()`, shown before track details arrive.
    PlaylistOutline { id: i64, generation: u64, info: Value, total: usize, track_ids: HashSet<i64> },
    /// A batch of songs for the open playlist (first screen, stream chunk, or diff).
    PlaylistBatch(Box<PlaylistBatch>),
    /// Cached playlist matched `trackUpdateTime`; only metadata refreshed.
    PlaylistUnchanged { id: i64, generation: u64, info: Value, changed: i64 },
    /// Background validation ended without replacing already-shown cached data.
    PlaylistLoadEnded { id: i64, generation: u64 },
    /// Cold playlist load failed before any songs could be shown.
    PlaylistFailed { id: i64, generation: u64, message: String },
    /// Play counts changed: the lists show them again.
    Counted,
    /// Lyrics and a cover found on NetEase for a local song.
    LocalInfo { token: u64, lines: Vec<lyrics::Line>, cover: String },
    SignedIn(String),
    Account { uid: i64, nickname: String, avatar: String, cookie: Option<String> },
    ProfileUpdated(Result<(String, String, i64), String>),
    AvatarUploaded(Result<bool, String>),
    PlaylistInfoUpdated { id: i64, result: Result<(String, String), String> },
    PlaylistCoverUploaded { id: i64, result: Result<bool, String> },
    /// The saved sign-in was confirmed expired by NetEase.
    AccountExpired,
    /// The account's playlists finished refreshing.
    PlaylistsRefreshed,
    /// The account's saved albums finished refreshing.
    AlbumsRefreshed { uid: i64, albums: Vec<Album> },
    /// Identifies this particular encode before it opens; plugins must never hold up Ready.
    SourcePrepared { token: u64, level: SourceLevel },
    /// Only clean, complete, non-preview transfers are eligible for whole-track analysis.
    SourceComplete { token: u64, stream: Stream },
    SourceIncomplete { token: u64 },
    SourceMeasured { token: u64, key: Option<String>, fallback_key: Option<String>, info: Option<loudness::Info> },
    Ready { token: u64, stream: Stream, preview: bool, lines: Vec<lyrics::Line>, format: String },
    /// How the playing local file is encoded, read from its header.
    Format { token: u64, format: String },
    Failed { token: u64, message: String },
}

/// Preloaded startup caches populated synchronously in `initial_state()` when
/// the app lands directly on `local_page`, then handed off to `net::run()` so
/// disk files are read once and frame 0 already renders the full library
/// without a `0 -> N` post-mount diff spike.
static PRELOADED_LIBRARY: Mutex<Option<local::Library>> = Mutex::new(None);
static PRELOADED_DOWNLOADS: Mutex<Option<downloads::Index>> = Mutex::new(None);
static PRELOADED_ACCOUNTS: Mutex<Option<accounts::AccountVault>> = Mutex::new(None);

/// Whether the desktop shell initially opens on the local music page (NetEase
/// disabled, or `modules.json` does not include `recommend`).
fn starts_on_local_page(netease: bool) -> bool {
    if !netease {
        return true;
    }
    let modules = enji_kit::store::read("modules.json");
    let Some(running) = modules["running"].as_array() else {
        return false;
    };
    !running.iter().any(|id| matches!(id.as_str(), Some("recommend")))
}

fn build_library_folders(library: &local::Library) -> Vec<Folder> {
    let mut folders: Vec<Folder> = library
        .folders
        .iter()
        .enumerate()
        .map(|(i, folder)| Folder {
            key: i as i64,
            path: folder.place(),
            name: folder.name.clone(),
            count: library.tracks.iter().filter(|track| track.folder == folder.url).count() as i64,
        })
        .collect();
    folders.shrink_to_fit();
    folders
}

#[cfg(not(test))]
fn apply_library_to_state(library: &local::Library, downloaded: &downloads::Index, state: &mut State) {
    let mut songs = local::library_songs(&library.tracks, downloaded);
    enji_kit::copies::set_copies(&songs);
    let seconds: f64 = songs.iter().map(|song| song.seconds).sum();
    let minutes = (seconds / 60.0).round() as i64;
    let folders = build_library_folders(library);
    state.has_local = !songs.is_empty();
    state.local_count = songs.len() as i64;
    state.local_hours = minutes / 60;
    state.local_minutes = minutes % 60;
    arrange(&mut songs, &state.order, state.order_reversed);
    songs.shrink_to_fit();
    state.local = songs;
    state.has_folders = !folders.is_empty();
    state.folders = folders;
}

/// The state at launch, with the settings saved last.
pub fn initial_state() -> State {
    #[cfg_attr(test, allow(unused_mut))]
    let mut state = state_from_settings(&store::settings());
    enji_kit::set_real_ip(state.real_ip_enabled, &state.real_ip);
    #[cfg(not(test))]
    {
        store::clear_report_cookie_file();
        let accounts_vault = accounts::AccountVault::load();
        let active_uid = accounts_vault.active().map_or(0, |a| a.uid);
        let account_list = accounts_vault.to_protocol(active_uid);
        state.accounts_count = account_list.len() as i64;
        state.accounts = account_list;
        if state.netease
            && let Some(active) = accounts_vault.active()
        {
            state.login = Login::In;
            state.nickname = active.nickname.clone();
            state.avatar = convert::cover(&active.avatar, 160);
            state.account_scroll_key = scroll_key("account", active.uid);
        }
        *PRELOADED_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(accounts_vault);

        if starts_on_local_page(state.netease) {
            let mut library = local::Library::load();
            let downloaded = downloads::Index::load();
            if downloaded.apply_origins(&mut library.tracks) {
                library.save();
            }
            if let Some(folder) = store::phone_music_dir() {
                let _ = std::fs::create_dir_all(&folder);
                library.folders = vec![local::Folder::new(local::file_url(&folder))];
                state.phone_folder = folder.to_string_lossy().to_string();
            }
            apply_library_to_state(&library, &downloaded, &mut state);
            *PRELOADED_LIBRARY.lock().unwrap_or_else(|e| e.into_inner()) = Some(library);
            *PRELOADED_DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner()) = Some(downloaded);
        }
    }
    state
}

fn state_from_settings(saved: &Value) -> State {
    let pick = |name: &str| saved[name].as_str().unwrap_or("").to_string();
    let netease = saved["netease"].as_bool().unwrap_or(true);
    let heart_mode = saved["heart_mode"].as_bool().unwrap_or(false);
    let ui_font = pick("ui_font").trim().to_string();
    let lyric_font = pick("lyric_font").trim().to_string();
    let track_font = pick("track_font").trim().to_string();
    let custom_fonts = fonts::load_custom_fonts(saved);
    let has_custom_fonts = !custom_fonts.is_empty();
    let font_options = fonts::build_options(
        &custom_fonts,
        &[],
        &[&ui_font, &lyric_font, &track_font],
    );
    let state = State {
        login: Login::Out,
        nickname: String::new(),
        avatar: MediaSource::new(""),
        member: false,
        qr: MediaSource::new(""),
        scanner: String::new(),
        scanner_avatar: MediaSource::new(""),
        // A phone cannot scan a code it shows: the NetEase app on it scans
        // it from the album.
        saves_code: cfg!(any(target_os = "ios", target_os = "android")),
        code_saved: false,
        save_error: String::new(),
        accounts: Vec::new(),
        accounts_count: 0,
        profile_edit_open: false,
        profile_gender: 0,
        account_busy: false,
        account_notice: String::new(),
        playlist_edit_open: false,
        playlist_edit_busy: false,
        playlist_edit_notice: String::new(),
        mine: Vec::new(),
        liked_list: None,
        created: Vec::new(),
        has_created: false,
        collected: Vec::new(),
        has_collected: false,
        collected_albums: Vec::new(),
        has_collected_albums: false,
        local_liked_list: None,
        local_playlists: Vec::new(),
        has_local_playlists: false,
        default_playlist: saved["default_playlist"].as_i64().unwrap_or(0),
        detail: Detail::Page,
        overlay_detail: Detail::Page,
        detail_overlay: false,
        detail_nav_tick: 0,
        artist_picker_open: false,
        artist_picker_items: Vec::new(),
        album: None,
        album_scroll_key: String::new(),
        album_songs: Vec::new(),
        album_description: String::new(),
        album_artist: String::new(),
        album_meta: String::new(),
        album_loading: false,
        album_subscribed: false,
        album_sub_busy: false,
        album_comments_open: false,
        album_comments: Vec::new(),
        album_has_comments: false,
        album_comments_total: 0,
        album_comments_loading: false,
        album_comments_more: false,
        artist: None,
        artist_scroll_key: String::new(),
        artist_songs: Vec::new(),
        artist_albums: Vec::new(),
        artist_description: String::new(),
        artist_loading: false,
        user: None,
        user_scroll_key: String::new(),
        user_level: 0,
        user_follows: String::new(),
        user_followeds: String::new(),
        user_listen_songs: String::new(),
        user_years: String::new(),
        user_created_playlists: Vec::new(),
        user_has_created_playlists: false,
        user_subscribed_playlists: Vec::new(),
        user_has_subscribed_playlists: false,
        user_top_songs: Vec::new(),
        user_has_top_songs: false,
        user_loading: false,
        user_error: String::new(),
        opened: None,
        opened_scroll_key: String::new(),
        opened_songs: Vec::new(),
        opened_description: String::new(),
        opened_loading: false,
        opened_more: false,
        opened_loaded: 0,
        opened_total: 0,
        opened_owner_id: 0,
        opened_owner: String::new(),
        opened_owner_avatar: MediaSource::new(""),
        opened_meta: String::new(),
        opened_is_default: false,
        detail_default_library: false,
        library_page_active: false,
        opened_has_current: false,
        opened_locate_index: 0,
        opened_locate_tick: 0,
        opened_locating: false,
        order: match pick("order").as_str() {
            "Plays" => SongOrder::Plays,
            "Name" => SongOrder::Name,
            "Artist" => SongOrder::Artist,
            "Added" => SongOrder::Added,
            _ => SongOrder::Default,
        },
        order_reversed: saved["order_reversed"].as_bool().unwrap_or(false),
        show_plays: saved["show_plays"].as_bool().unwrap_or(true),
        opened_owned: false,
        local: Vec::new(),
        has_local: false,
        local_count: 0,
        local_hours: 0,
        local_minutes: 0,
        folders: Vec::new(),
        has_folders: false,
        scanning: false,
        scan_done: 0,
        scan_total: 0,
        auto_matching: false,
        match_done: 0,
        match_total: 0,
        matching: None,
        match_candidates: Vec::new(),
        match_loading: false,
        has_match_candidates: false,
        phone_folder: String::new(),
        history: Vec::new(),
        has_history: false,
        adding: None,
        deleting: None,
        delete_download_url: String::new(),
        delete_download_title: String::new(),
        delete_download_open: false,
        naming: false,
        naming_local: false,
        current: None,
        current_id: 0,
        current_liked: false,
        queue: Vec::new(),
        queue_at: 0,
        play_next_count: 0,
        mode: match pick("mode").as_str() {
            "RepeatOne" => PlayMode::RepeatOne,
            "Shuffle" => PlayMode::Shuffle,
            "Heart" if netease && heart_mode => PlayMode::Heart,
            _ => PlayMode::RepeatAll,
        },
        playing: false,
        buffering: false,
        preview: false,
        sleep_timer_active: false,
        sleep_timer_end_of_track: false,
        sleep_timer_minutes: 0,
        sleep_timer_countdown: String::new(),
        profile: None,
        account_scroll_key: String::new(),
        listen_years: Vec::new(),
        has_listen_years: false,
        top_songs: Vec::new(),
        has_top_songs: false,
        top_range: TopRange::All,
        medals: Vec::new(),
        has_medals: false,
        medal_count: 0,
        annual_report: saved["annual_report"].as_bool().unwrap_or(true),
        // On a Mac closing a window has never quit an application.
        on_close: match pick("on_close").as_str() {
            "Background" => CloseAction::Background,
            "Quit" => CloseAction::Quit,
            _ if cfg!(target_os = "macos") => CloseAction::Background,
            _ => CloseAction::Quit,
        },
        desktop: cfg!(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "watchos"))),
        report_url: String::new(),
        cookie_file: String::new(),
        cookie_domain: ".music.163.com".into(),
        report_close: ".btn-close".into(),
        report_agent: annual_report::REPORT_AGENT.into(),
        report_init_script: annual_report::REPORT_INIT_SCRIPT.into(),
        plugins_open: false,
        loudness_enabled: saved["loudness_enabled"].as_bool().unwrap_or(false),
        loudness_provider: pick("loudness_provider"),
        has_gain_plugins: false,
        has_track_actions: false,
        has_player_actions: false,
        plugin_action_song: None,
        plugin_action_player: false,
        plugin_action_token: 0,
        plugins: Vec::new(),
        has_plugins: false,
        offers: Vec::new(),
        has_offers: false,
        offers_loading: false,
        downloads: Vec::new(),
        has_downloads: false,
        current_downloading: false,
        current_download: 0.0,
        format: String::new(),
        lyric_now: String::new(),
        lyric_now_translation: String::new(),
        lyric_now_path: String::new(),
        lyric_now_ruby: String::new(),
        lyric_next_ruby: String::new(),
        lyric_next: String::new(),
        total: "0:00".into(),
        progress: 0.0,
        elapsed: "0:00".into(),
        lyric_lit: -1.0,
        lyric_clock: 0.0,
        lyric_since: 0.0,
        cover_pulse_soft: 0,
        cover_pulse: 0,
        cover_pulse_strong: 0,
        volume: (saved["volume"].as_f64().unwrap_or(0.8).clamp(0.0, 1.0) * 100.0).round() + 0.0,
        lyrics: Vec::new(),
        lyrics_near: Vec::new(),
        has_lyrics: false,
        line: 0,
        scroll_to: 0,
        scroll_tick: 0,
        browsing: false,
        panel: Panel::Lyrics,
        panel_open: false,
        comments_enabled: saved["comments_enabled"].as_bool().unwrap_or(true),
        details_enabled: saved["details_enabled"].as_bool().unwrap_or(true),
        comments: Vec::new(),
        comments_total: 0,
        comments_loading: false,
        comments_more: false,
        details: None,
        details_loading: false,
        netease,
        online_info: saved["online_info"].as_bool().unwrap_or(true),
        report_listening: saved["report_listening"].as_bool().unwrap_or(true),
        heart_mode,
        fm: false,
        fm_on_start: saved["fm_on_start"].as_bool().unwrap_or(false),
        fm_opened: 0,
        android: cfg!(target_os = "android"),
        windows: cfg!(target_os = "windows"),
        linux: cfg!(target_os = "linux"),
        usb_exclusive: saved["usb_exclusive"].as_bool().unwrap_or(false),
        usb_available: crate::audio::exclusive_available(),
        usb_plugged: false,
        usb_refused: false,
        usb_format: String::new(),
        together: saved["together"].as_bool().unwrap_or(false),
        together_open: false,
        together_room: String::new(),
        together_busy: false,
        together_struggling: false,
        together_users: Vec::new(),
        together_alone: false,
        together_link: String::new(),
        quality: match pick("quality").as_str() {
            "Standard" => Quality::Standard,
            "Higher" => Quality::Higher,
            "Exhigh" => Quality::Exhigh,
            "Lossless" => Quality::Lossless,
            "Hires" => Quality::Hires,
            "Jyeffect" => Quality::Jyeffect,
            "Jymaster" => Quality::Jymaster,
            "Sky" => Quality::Sky,
            "Vivid" => Quality::Vivid,
            _ => Quality::Exhigh,
        },
        show_translation: saved["show_translation"].as_bool().unwrap_or(true),
        show_furigana: saved["show_furigana"].as_bool().unwrap_or(true),
        lyric_size: parse_lyric_size(&pick("lyric_size")),
        lyric_align: parse_lyric_align(&pick("lyric_align")),
        lyric_metrics: lyric_metrics(&parse_lyric_size(&pick("lyric_size"))),
        backdrop: saved["backdrop"].as_bool().unwrap_or(true),
        cover_glow: saved["cover_glow"].as_bool().unwrap_or(true),
        low_power: match saved["low_power"].as_bool() {
            Some(true) => LowPowerMode::On,
            Some(false) => LowPowerMode::Off,
            None => LowPowerMode::Auto,
        },
        show_format: saved["show_format"].as_bool().unwrap_or(true),
        cover_lyrics: saved["cover_lyrics"].as_bool().unwrap_or(true),
        word_lyrics: saved["word_lyrics"].as_bool().unwrap_or(true),
        hot_search: saved["hot_search"].as_bool().unwrap_or(true),
        desktop_lyrics: saved["desktop_lyrics"].as_bool().unwrap_or(false),
        desktop_lyrics_locked: saved["desktop_lyrics_locked"].as_bool().unwrap_or(false),
        desktop_lyrics_supported: bern::overlay::supported(),
        desktop_style_supported: bern::overlay::supported(),
        desktop_style: desktop_style::load(&saved["desktop_style"]),
        bern_credit: saved["bern_credit"].as_bool().unwrap_or(true),
        bern_link_supported: false,
        github_link_supported: false,
        external_ai_available: bern::external_ai::available(),
        auto_check_updates: saved["auto_check_updates"].as_bool().unwrap_or(true),
        update_checking: false,
        update_available: false,
        update_badge: 0,
        update_modal_open: false,
        update_version: String::new(),
        update_notes: String::new(),
        update_url: String::new(),
        update_can_download: false,
        update_asset_name: String::new(),
        update_asset_size: 0,
        update_stage: String::new(),
        update_progress: 0.0,
        update_downloaded_bytes: 0,
        update_progress_text: String::new(),
        update_status_text: String::new(),
        update_download_label: String::new(),
        update_action_label: String::new(),
        update_saved_path: String::new(),
        speaker_lyrics: saved["speaker_lyrics"].as_bool().unwrap_or(true),
        phone: cfg!(any(target_os = "ios", target_os = "android")),
        appearance: match pick("appearance").as_str() {
            "Light" => Appearance::Light,
            "Dark" => Appearance::Dark,
            _ => Appearance::System,
        },
        web_ui_available: false,
        real_ip_enabled: saved["real_ip_enabled"].as_bool().unwrap_or(false),
        real_ip: saved["real_ip"]
            .as_str()
            .and_then(|s| enji_kit::parse_real_ip(s).ok())
            .unwrap_or_default(),
        web_ui_enabled: saved["web_ui_enabled"].as_bool().unwrap_or(false),
        web_ui_port: saved["web_ui_port"]
            .as_str()
            .map(str::trim)
            .map(str::to_string)
            .unwrap_or_else(|| DEFAULT_WEB_UI_PORT.into()),
        web_ui_running: false,
        web_ui_local_url: String::new(),
        web_ui_lan_url: String::new(),
        web_ui_qr: MediaSource::new(""),
        web_ui_can_open: false,
        web_ui_error: String::new(),
        notice: String::new(),
        notice_key: 0,
        has_notice: false,
        error: String::new(),
        error_key: 0,
        has_error: false,
        folder_refused: false,
        folder_refused_key: 0,
        mini_window_supported: cfg!(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux"
        )),
        mini_window: false,
        mini_window_blur: saved["mini_window_blur"].as_bool().unwrap_or(true),
        mini_window_snap: saved["mini_window_snap"].as_bool().unwrap_or(true),
        mini_window_theme: match pick("mini_window_theme").as_str() {
            "Light" => MiniWindowTheme::Light,
            "Dark" => MiniWindowTheme::Dark,
            _ => MiniWindowTheme::Follow,
        },
        mini_window_lyric_effect: match pick("mini_window_lyric_effect").as_str() {
            "None" | "none" => DesktopLyricEffect::None,
            "Outline" | "outline" => DesktopLyricEffect::Outline,
            _ => DesktopLyricEffect::Shadow,
        },
        mini_volume_open: false,
        mini_playlist_open: false,
        mini_playlist_scroll_tick: 0,
        mini_height: MINI_BAR_HEIGHT,
        mini_backdrop: String::new(),
        mini_appearance: String::new(),
        mini_lyric_effect_name: String::new(),
        mini_lyric_size: 12.79,
        mini_lyric_opacity: 1.0,
        mini_lyric_text: "Enji Music".into(),
        mini_lyric_duration: 8.0,
        mini_lyric_key: String::new(),
        mini_queue: Vec::new(),
        mini_has_queue: false,
        ui_font,
        lyric_font,
        track_font,
        fonts_available: false,
        font_options,
        custom_fonts,
        has_custom_fonts,
        runtime_log_revision: bern::logs::latest_seq().min(i64::MAX as u64) as i64,
        runtime_log_level: crate::from_bern_log_level(bern::logs::level()),
        keys: keys::load(&saved["shortcuts"]),
        default_keys: keys::defaults(),
        keys_changed: false,
        global_shortcuts_supported: bern::global_shortcut::supported(),
        global_shortcuts_enabled: saved["global_shortcuts_enabled"].as_bool().unwrap_or(true),
        global_keys: keys::load_global(&saved["global_shortcuts"]),
        default_global_keys: keys::global_defaults(),
        global_keys_changed: false,
        shortcut_notice: None,
        shortcut_notice_key: 0,
    };
    let mut state = state;
    state.keys_changed = state.keys != state.default_keys;
    state.global_keys_changed = state.global_keys != state.default_global_keys;
    sync_mini_derived(&mut state);
    state
}

fn sync_mini_lyric_text(s: &mut State) {
    let lyric = s.lyric_now.trim();
    let has_lyric = !lyric.is_empty();
    let next_text = if has_lyric {
        lyric
    } else if let Some(title) = s.current.as_ref().map(|c| c.name.trim()).filter(|t| !t.is_empty()) {
        title
    } else {
        "Enji Music"
    };
    if s.mini_lyric_text != next_text {
        s.mini_lyric_text.clear();
        s.mini_lyric_text.push_str(next_text);
    }

    s.mini_lyric_duration = if has_lyric && s.line >= 0 {
        let idx = s.line as usize;
        match (s.lyrics.get(idx), s.lyrics.get(idx + 1)) {
            (Some(cur), Some(next)) if next.time > cur.time => {
                (next.time - cur.time).clamp(2.5, 16.0)
            }
            _ => 8.0,
        }
    } else {
        8.0
    };

    let line_tag = if has_lyric { s.line } else { -1 };
    let key_matches = {
        let mut parts = s.mini_lyric_key.splitn(3, ':');
        parts.next().and_then(|v| v.parse::<i64>().ok()) == Some(s.current_id)
            && parts.next().and_then(|v| v.parse::<i64>().ok()) == Some(line_tag)
            && parts.next() == Some(next_text)
    };
    if !key_matches {
        use std::fmt::Write;
        s.mini_lyric_key.clear();
        let _ = write!(
            &mut s.mini_lyric_key,
            "{}:{}:{}",
            s.current_id, line_tag, next_text
        );
    }
}

fn sync_mini_scalars(s: &mut State) {
    s.mini_height = MINI_BAR_HEIGHT
        + if s.mini_volume_open { MINI_VOLUME_HEIGHT } else { 0.0 }
        + if s.mini_playlist_open { MINI_PLAYLIST_HEIGHT } else { 0.0 };

    let backdrop = if s.mini_window_blur { "acrylic" } else { "solid" };
    if s.mini_backdrop != backdrop {
        s.mini_backdrop.clear();
        s.mini_backdrop.push_str(backdrop);
    }

    let appearance = match s.mini_window_theme {
        MiniWindowTheme::Light => "light",
        MiniWindowTheme::Dark => "dark",
        MiniWindowTheme::Follow => match s.appearance {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
            Appearance::System => "system",
        },
    };
    if s.mini_appearance != appearance {
        s.mini_appearance.clear();
        s.mini_appearance.push_str(appearance);
    }

    let effect = match s.mini_window_lyric_effect {
        DesktopLyricEffect::None => "none",
        DesktopLyricEffect::Shadow => "shadow",
        DesktopLyricEffect::Outline => "outline",
    };
    if s.mini_lyric_effect_name != effect {
        s.mini_lyric_effect_name.clear();
        s.mini_lyric_effect_name.push_str(effect);
    }

    let primary = s.desktop_style.primary_size.clamp(10.0, 72.0);
    s.mini_lyric_size = 11.5 + ((primary - 10.0) / 62.0) * 4.0;
    s.mini_lyric_opacity = s.desktop_style.opacity.clamp(35.0, 100.0) / 100.0;
    sync_mini_lyric_text(s);
}

fn sync_mini_derived(s: &mut State) {
    sync_mini_scalars(s);

    s.mini_has_queue = !s.queue.is_empty();
    let row_vip = |song: &Song| {
        song.vip && !song.unavailable && !song.downloaded && song.file.is_empty()
    };
    let queue_matches = s.mini_queue.len() == s.queue.len()
        && s.mini_queue.iter().zip(s.queue.iter()).all(|(row, song)| {
            row.index == song.index
                && row.current == (song.index == s.queue_at)
                && row.vip == row_vip(song)
                && row.name == song.name
                && row.artists == song.artists
                && row.duration == song.duration
        });
    if !queue_matches {
        s.mini_queue = s
            .queue
            .iter()
            .map(|song| MiniQueueRow {
                index: song.index,
                name: song.name.clone(),
                artists: song.artists.clone(),
                duration: song.duration.clone(),
                alt: song.index % 2 != 0,
                current: song.index == s.queue_at,
                vip: row_vip(song),
            })
            .collect();
    }
}

fn parse_lyric_size(raw: &str) -> LyricSize {
    match raw {
        "ExtraSmall" => LyricSize::ExtraSmall,
        "Small" => LyricSize::Small,
        "Large" => LyricSize::Large,
        "ExtraLarge" => LyricSize::ExtraLarge,
        _ => LyricSize::Standard,
    }
}

fn parse_lyric_align(raw: &str) -> LyricAlign {
    match raw {
        "Center" => LyricAlign::Center,
        "Trailing" => LyricAlign::Trailing,
        _ => LyricAlign::Leading,
    }
}

fn step_lyric_size(size: &LyricSize, larger: bool) -> LyricSize {
    match (size, larger) {
        (LyricSize::ExtraSmall, false) => LyricSize::ExtraSmall,
        (LyricSize::ExtraSmall, true) => LyricSize::Small,
        (LyricSize::Small, false) => LyricSize::ExtraSmall,
        (LyricSize::Small, true) => LyricSize::Standard,
        (LyricSize::Standard, false) => LyricSize::Small,
        (LyricSize::Standard, true) => LyricSize::Large,
        (LyricSize::Large, false) => LyricSize::Standard,
        (LyricSize::Large, true) => LyricSize::ExtraLarge,
        (LyricSize::ExtraLarge, false) => LyricSize::Large,
        (LyricSize::ExtraLarge, true) => LyricSize::ExtraLarge,
    }
}

fn lyric_metrics(size: &LyricSize) -> LyricMetrics {
    match size {
        LyricSize::ExtraSmall => LyricMetrics {
            desktop_current: 25,
            desktop_other: 20,
            desktop_tr_current: 14,
            desktop_tr_other: 13,
            compact_current: 20,
            compact_other: 16,
            compact_tr: 12,
            padding_y: 8,
        },
        LyricSize::Small => LyricMetrics {
            desktop_current: 28,
            desktop_other: 23,
            desktop_tr_current: 16,
            desktop_tr_other: 14,
            compact_current: 23,
            compact_other: 18,
            compact_tr: 13,
            padding_y: 9,
        },
        LyricSize::Standard => LyricMetrics {
            desktop_current: 32,
            desktop_other: 26,
            desktop_tr_current: 18,
            desktop_tr_other: 16,
            compact_current: 26,
            compact_other: 21,
            compact_tr: 15,
            padding_y: 10,
        },
        LyricSize::Large => LyricMetrics {
            desktop_current: 37,
            desktop_other: 30,
            desktop_tr_current: 21,
            desktop_tr_other: 18,
            compact_current: 30,
            compact_other: 24,
            compact_tr: 17,
            padding_y: 11,
        },
        LyricSize::ExtraLarge => LyricMetrics {
            desktop_current: 43,
            desktop_other: 35,
            desktop_tr_current: 24,
            desktop_tr_other: 21,
            compact_current: 35,
            compact_other: 28,
            compact_tr: 20,
            padding_y: 12,
        },
    }
}

/// The settings of `state` as they are kept.
fn save_settings(state: &State) {
    store::save_settings(&settings_value(state));
}

fn settings_value(state: &State) -> Value {
    let mut map = serde_json::Map::new();
    let mut set = |key: &str, value: Value| {
        map.insert(key.to_string(), value);
    };
    set("volume", json!(state.volume / 100.0));
    set("loudness_enabled", json!(state.loudness_enabled));
    set("loudness_provider", json!(state.loudness_provider));
    set("mode", json!(format!("{:?}", state.mode)));
    set("quality", json!(format!("{:?}", state.quality)));
    set("show_translation", json!(state.show_translation));
    set("show_furigana", json!(state.show_furigana));
    set("lyric_size", json!(format!("{:?}", state.lyric_size)));
    set("lyric_align", json!(format!("{:?}", state.lyric_align)));
    set("backdrop", json!(state.backdrop));
    set("cover_glow", json!(state.cover_glow));
    set(
        "low_power",
        match state.low_power {
            LowPowerMode::On => Value::Bool(true),
            LowPowerMode::Off => Value::Bool(false),
            LowPowerMode::Auto => Value::Null,
        },
    );
    set("show_format", json!(state.show_format));
    set("cover_lyrics", json!(state.cover_lyrics));
    set("word_lyrics", json!(state.word_lyrics));
    set("hot_search", json!(state.hot_search));
    set("desktop_lyrics", json!(state.desktop_lyrics));
    set("desktop_lyrics_locked", json!(state.desktop_lyrics_locked));
    set("desktop_style", desktop_style::save(&state.desktop_style));
    set("mini_window_blur", json!(state.mini_window_blur));
    set("mini_window_snap", json!(state.mini_window_snap));
    set(
        "mini_window_theme",
        json!(format!("{:?}", state.mini_window_theme)),
    );
    set(
        "mini_window_lyric_effect",
        json!(format!("{:?}", state.mini_window_lyric_effect)),
    );
    set("bern_credit", json!(state.bern_credit));
    set("auto_check_updates", json!(state.auto_check_updates));
    set("speaker_lyrics", json!(state.speaker_lyrics));
    set(
        "plugins",
        json!(
            state
                .plugins
                .iter()
                .filter(|plugin| plugin.enabled)
                .map(|plugin| plugin.id.clone())
                .collect::<Vec<_>>()
        ),
    );
    set(
        "plugin_writes",
        Value::Object(
            state
                .plugins
                .iter()
                .filter(|p| p.enabled)
                .map(|p| {
                    (
                        p.id.clone(),
                        json!({
                            "playback_control": p.playback_control,
                            "audio_gain": p.audio_gain,
                        }),
                    )
                })
                .collect(),
        ),
    );
    set("appearance", json!(format!("{:?}", state.appearance)));
    set("real_ip_enabled", json!(state.real_ip_enabled));
    set("real_ip", json!(state.real_ip));
    set("web_ui_enabled", json!(state.web_ui_enabled));
    set("web_ui_port", json!(state.web_ui_port));
    set("netease", json!(state.netease));
    set("online_info", json!(state.online_info));
    set("comments_enabled", json!(state.comments_enabled));
    set("details_enabled", json!(state.details_enabled));
    set("report_listening", json!(state.report_listening));
    set("annual_report", json!(state.annual_report));
    set("on_close", json!(format!("{:?}", state.on_close)));
    set("heart_mode", json!(state.heart_mode));
    set("fm_on_start", json!(state.fm_on_start));
    set("usb_exclusive", json!(state.usb_exclusive));
    set("together", json!(state.together));
    set("order", json!(format!("{:?}", state.order)));
    set("order_reversed", json!(state.order_reversed));
    set("show_plays", json!(state.show_plays));
    set("default_playlist", json!(state.default_playlist));
    set("ui_font", json!(state.ui_font));
    set("lyric_font", json!(state.lyric_font));
    set("track_font", json!(state.track_font));
    set("custom_fonts", fonts::save_custom_fonts(&state.custom_fonts));
    set("shortcuts", keys::save(&state.keys, &state.default_keys));
    set("global_shortcuts_enabled", json!(state.global_shortcuts_enabled));
    set(
        "global_shortcuts",
        keys::save_global(&state.global_keys, &state.default_global_keys),
    );
    Value::Object(map)
}

/// How long to wait before each new try at a song's address, all told a
/// few seconds, as long as a refusal has been seen to last.
const SONG_URL_WAITS: [Duration; 9] = [
    Duration::from_millis(200),
    Duration::from_millis(300),
    Duration::from_millis(500),
    Duration::from_millis(700),
    Duration::from_millis(1000),
    Duration::from_millis(1000),
    Duration::from_millis(1500),
    Duration::from_millis(1500),
    Duration::from_millis(2000),
];

/// `call` until it is not refused, waiting `waits` between tries. NetEase
/// can answer a call for a song's address with code -460, "your network
/// looks risky", and give the address on another try; the client reports
/// any such code as an invalid parameter, which these calls, with their
/// fixed parameters, never have.
async fn retried<T, F: Future<Output = Result<T, NcmError>>>(waits: &[Duration], mut call: impl FnMut() -> F) -> Result<T, NcmError> {
    for wait in waits {
        match call().await {
            Err(NcmError::InvalidParam(_)) => tokio::time::sleep(*wait).await,
            answer => return answer,
        }
    }
    call().await
}

const SONG_URL_PATH: &str = "/api/song/enhance/player/url/v1";

/// The eapi client fields that ask for 高清臻音, 超清母带 and 沉浸环绕声 and are
/// answered with them: one consistent Android client fingerprint, including
/// the user agent. The desktop profile is quietly served plain lossless for
/// these tiers. Only the song address request adds these fields; the account
/// cookie and the shared client keep the desktop profile the rest of the app
/// signs in with.
const ENHANCED_PROFILE: &str = "os=android; appver=9.5.61; osver=14; channel=xiaomi";

/// The enhanced tiers above Hi-Res: asked as `jyeffect`, `jymaster`, `sky`
/// or `vivid`.
fn enhanced(level: &str) -> bool {
    matches!(level, "jyeffect" | "jymaster" | "sky" | "vivid")
}

/// The body of the song address request for `level`: lossless tiers ask for
/// FLAC, the rest for MP3. `sky` asks for the stereo rendering (`ste`), as the
/// service's default is 5.1 and this player outputs stereo. `vivid` answers
/// with an AV3A track whatever the encode type asked for; it keeps MP3 like
/// the rest of the non-lossless tiers.
fn song_url_body(id: &str, level: &str) -> Value {
    let lossless = matches!(level, "lossless" | "hires" | "jyeffect" | "jymaster" | "sky");
    let mut body = json!({
        "ids": format!("[{id}]"),
        "level": level,
        "encodeType": if lossless { "flac" } else { "mp3" },
    });
    if level == "sky" {
        body["immerseType"] = json!("ste");
    }
    body
}

/// The cookie header for a song address request: the signed-in account's
/// cookie, with the Android client fields appended for an enhanced tier.
fn song_url_cookie(level: &str, account: Option<&str>) -> Option<String> {
    if !enhanced(level) {
        return None;
    }
    let account = account.unwrap_or("").trim().trim_end_matches(';').trim_end();
    Some(if account.is_empty() {
        ENHANCED_PROFILE.to_string()
    } else {
        format!("{account}; {ENHANCED_PROFILE}")
    })
}

/// The user agent a song address request names: the desktop client's, except
/// for an enhanced tier, which uses the same Android client its fields name.
fn song_url_agent(level: &str) -> &'static str {
    if enhanced(level) { "android" } else { "pc" }
}

fn song_url_options(level: &str) -> RequestOption {
    let mut options = enji_kit::request_option(CryptoType::Eapi);
    // The client's cookies call it a Windows PC, on every system. Beside
    // them its default user agent, an iPhone's, gets half of these calls
    // refused; the desktop one none in thirty.
    options.ua = Some(choose_user_agent("api", song_url_agent(level)).to_string());
    // The cookie signed in now, from memory: the cookie file may lag behind a
    // recent sign-in or account switch.
    options.cookie = song_url_cookie(level, enji_kit::cookie().as_deref());
    options
}

/// The answer to where the song `name` plays from, or what to tell the
/// listener: a refusal is tried again, and shown only if it lasts.
pub(crate) async fn song_url(client: &ApiClient, name: &str, id: &str, level: &str) -> Result<ApiResponse, String> {
    let body = song_url_body(id, level);
    let options = song_url_options(level);
    retried(&SONG_URL_WAITS, || client.request(SONG_URL_PATH, body.clone(), options.clone())).await.map_err(|e| match e {
        NcmError::InvalidParam(_) => format!("网易云暂时取不到《{name}》的音源，请稍后再试"),
        e => format!("取不到《{name}》的音源：{e}"),
    })
}

/// The level the song address request takes for `quality`.
fn level(quality: Quality) -> &'static str {
    match quality {
        Quality::Standard => "standard",
        Quality::Higher => "higher",
        Quality::Exhigh => "exhigh",
        Quality::Lossless => "lossless",
        Quality::Hires => "hires",
        Quality::Jyeffect => "jyeffect",
        Quality::Jymaster => "jymaster",
        Quality::Sky => "sky",
        Quality::Vivid => "vivid",
    }
}

/// Writes the shared state and wakes the engine.
#[derive(Clone)]
struct Shared {
    state: Arc<Mutex<SharedState>>,
    waker: Option<Waker>,
    /// The state changed since the engine last took it in.
    changed: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveToast {
    Notice(i64),
    Error(i64),
    Shortcut(i64),
}

fn active_toast(state: &State) -> Option<ActiveToast> {
    if state.has_notice {
        Some(ActiveToast::Notice(state.notice_key))
    } else if state.has_error {
        Some(ActiveToast::Error(state.error_key))
    } else if state.shortcut_notice.is_some() {
        Some(ActiveToast::Shortcut(state.shortcut_notice_key))
    } else {
        None
    }
}

impl Shared {
    fn update(&self, change: impl FnOnce(&mut State)) {
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            change(&mut guard.state);
            sync_mini_derived(&mut guard.state);
            guard.mark(state_sync::DIRTY_AUTO);
        }
        self.changed.store(true, Ordering::Release);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }

    /// Update only lightweight scalar / small fields without scanning `mini_queue`
    /// or comparing/cloning any heavy `Vec` collections on wake.
    fn update_scalars(&self, change: impl FnOnce(&mut State)) {
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            change(&mut guard.state);
            sync_mini_scalars(&mut guard.state);
            guard.mark(state_sync::DIRTY_SCALARS);
        }
        self.changed.store(true, Ordering::Release);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }

    /// Fast path for lyric line transitions and blur/browsing updates: skips
    /// `mini_queue` diffing and lets `EnjiEngine::wake` update lyric flags in place
    /// without cloning any large `Vec` or lyric text strings.
    fn update_lyrics_line(&self, change: impl FnOnce(&mut State)) {
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            change(&mut guard.state);
            sync_mini_lyric_text(&mut guard.state);
            guard.mark(state_sync::DIRTY_LYRICS_LINE);
        }
        self.changed.store(true, Ordering::Release);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }

    /// Change what moves many times a second. The core's state, with every
    /// list in it, stays out of this: it costs too much to send so often.
    fn live(&self, change: impl FnOnce(&mut enji_kit::live::Live)) {
        if !enji_kit::live::update(change) {
            return;
        }
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }

    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.state.lock().unwrap_or_else(|e| e.into_inner()).state)
    }

    fn tell(&self, message: impl Into<String>) {
        let message = message.into();
        // One at a time: the newest says what just happened.
        self.update_scalars(|s| {
            s.notice = message;
            s.notice_key += 1;
            s.has_notice = true;
            s.has_error = false;
            s.shortcut_notice = None;
        });
    }

    fn fail(&self, message: impl Into<String>) {
        let message = message.into();
        self.update_scalars(|s| {
            s.error = message;
            s.error_key += 1;
            s.has_error = true;
            s.has_notice = false;
            s.shortcut_notice = None;
        });
    }

    /// Clear transient toast flags, optionally guarded by `only_if` so an
    /// expiring timer never clobbers a newer notice emitted concurrently.
    fn clear_toast(&self, only_if: Option<ActiveToast>) {
        let mut cleared = false;
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let current = active_toast(&guard.state);
            if current.is_some() && (only_if.is_none() || current == only_if) {
                guard.state.has_notice = false;
                guard.state.has_error = false;
                guard.state.shortcut_notice = None;
                sync_mini_scalars(&mut guard.state);
                guard.mark(state_sync::DIRTY_SCALARS);
                cleared = true;
            }
        }
        if cleared {
            self.changed.store(true, Ordering::Release);
            if let Some(waker) = &self.waker {
                waker.wake();
            }
        }
    }
}

struct LocalReader {
    url: String,
    stream: Stream,
    done: Arc<(Mutex<bool>, Condvar)>,
}

struct LocalReadTask {
    done: Arc<(Mutex<bool>, Condvar)>,
    file: local::AudioFile,
    inspect_loudness: bool,
    scanned: Option<local::Track>,
    source_url: String,
    name: String,
    jobs: mpsc::UnboundedSender<Job>,
    token: u64,
    native_path: Option<PathBuf>,
    stream: Stream,
    lines: Vec<lyrics::Line>,
}

fn spawn_local_reader_worker() -> Option<std::sync::mpsc::Sender<LocalReadTask>> {
    let (tx, rx) = std::sync::mpsc::channel::<LocalReadTask>();
    std::thread::Builder::new()
        .name("enji-local-reader".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            for task in rx {
                run_local_read_task(task);
            }
        })
        .ok()?;
    Some(tx)
}

fn run_local_read_task(task: LocalReadTask) {
    // Declared before `file` so `file` drops (closing the OS handle)
    // before `DoneGuard` notifies any waiter deleting this file.
    let _done = DoneGuard(task.done);
    let mut file = task.file;
    let stream = task.stream;
    if stream.cancelled() {
        return;
    }
    let (key, tag) = if task.inspect_loudness {
        match local::opened_loudness(task.scanned.as_ref(), &task.source_url, &task.name, &mut file) {
            Ok(level) => level,
            Err(e) => {
                let _ = task.jobs.send(Job::Failed {
                    token: task.token,
                    message: format!("读完音频标签后无法回到《{}》开头：{e}", task.name),
                });
                return;
            }
        }
    } else {
        (None, None)
    };
    let _ = task.jobs.send(Job::SourcePrepared {
        token: task.token,
        level: SourceLevel::new(key.clone(), tag, false),
    });
    if task.native_path.is_some() {
        let intact = file.len() > 0 && file.revision_matches(&task.source_url, key.as_deref());
        // Close the tag-probe handle immediately before playback opens its own handle.
        drop(file);
        if stream.cancelled() {
            return;
        }
        let _ = task.jobs.send(Job::Ready {
            token: task.token,
            stream: stream.clone(),
            preview: false,
            lines: task.lines,
            format: String::new(),
        });
        if intact {
            let _ = task.jobs.send(Job::SourceComplete { token: task.token, stream });
        } else {
            let _ = task.jobs.send(Job::SourceIncomplete { token: task.token });
        }
        return;
    }
    let _ = task.jobs.send(Job::Ready {
        token: task.token,
        stream: stream.clone(),
        preview: false,
        lines: task.lines,
        format: String::new(),
    });
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        match file.read(&mut chunk) {
            Ok(0) if file.revision_matches(&task.source_url, key.as_deref()) => {
                stream.finish();
                let _ = task.jobs.send(Job::SourceComplete { token: task.token, stream });
                break;
            }
            Ok(0) | Err(_) => {
                stream.fail();
                let _ = task.jobs.send(Job::SourceIncomplete { token: task.token });
                break;
            }
            Ok(n) if !stream.cancelled() => stream.push(&chunk[..n]),
            Ok(_) => break,
        }
    }
}

struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
        *done = true;
        cvar.notify_all();
    }
}

enum SleepTimer {
    Off,
    Until { deadline: Instant, minutes: i64 },
    EndOfTrack,
}

fn parse_sleep_timer_minutes(text: &str) -> Result<i64, &'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("请输入 1 到 480 之间的分钟数");
    }
    let minutes = trimmed
        .parse::<i64>()
        .map_err(|_| "请输入 1 到 480 之间的整数分钟")?;
    if !(MIN_SLEEP_TIMER_MINUTES..=MAX_SLEEP_TIMER_MINUTES).contains(&minutes) {
        return Err("定时关闭时长需在 1 到 480 分钟之间");
    }
    Ok(minutes)
}

fn format_sleep_countdown(remaining_secs: u64) -> String {
    let hours = remaining_secs / 3600;
    let minutes = (remaining_secs % 3600) / 60;
    let seconds = remaining_secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

struct Worker {
    http: OnceLock<reqwest::Client>,
    jobs: mpsc::UnboundedSender<Job>,
    shared: Shared,
    audio: Audio,
    normalization: Normalization,
    queue_revision: u64,
    lyrics_revision: u64,
    menu_playback: Option<u64>,
    uid: i64,
    accounts: accounts::AccountVault,
    adding_account: bool,
    profile_gender: i64,
    profile_birthday: i64,
    profile_province: i64,
    profile_city: i64,
    signing_in: Option<JoinHandle<()>>,
    queue: Vec<Song>,
    at: usize,
    /// Each song started gets a new token; late answers for an older one
    /// are dropped.
    token: u64,
    /// The token of the song last counted as played.
    counted: u64,
    /// Songs that failed one after the other, so a list of grey songs does
    /// not skip forever.
    failures: u32,
    lines: Vec<lyrics::Line>,
    position: f64,
    paused: bool,
    /// The song downloading, stopped when another starts.
    stream: Option<Stream>,
    /// Active local-file reader task, tracked so its OS file handle can be
    /// deterministically closed before deleting the file on Windows.
    local_reader: Option<LocalReader>,
    /// Reusable single-thread worker queue for local track probing/reading,
    /// spawned lazily on the first local play so track switches don't churn OS threads.
    local_reader_tx: Option<std::sync::mpsc::Sender<LocalReadTask>>,
    /// The lyrics are being scrolled by hand right now, and when that last
    /// stopped.
    scrolling: bool,
    scrolled_at: Instant,
    /// The queue's shuffled order, kept as Misuzu Music keeps it.
    shuffle: Shuffle,
    /// Consecutive Play Next requests immediately after `at`, latest first.
    play_next_count: usize,
    /// The songs whose comments and details are loaded, and the comment
    /// page reached.
    comments_for: i64,
    comments_page: u32,
    details_for: i64,
    comments_generation: u64,
    details_generation: u64,
    /// Open album comments pagination and subscription request guards.
    album_comments_for: i64,
    album_comments_page: u32,
    album_comments_generation: u64,
    album_sub_generation: u64,
    /// The songs the account likes.
    liked: std::collections::HashSet<i64>,
    /// Local playlists and local liked songs kept on this device.
    local_playlists: crate::playlists::LocalPlaylists,
    /// The volume before muting, to come back to.
    unmuted: f64,
    /// The local library as it is kept.
    library: local::Library,
    /// The NetEase songs of the downloaded files.
    downloaded: downloads::Index,
    /// The playing song's cover for the system's now playing, by the token
    /// of the song it is for.
    now_artwork: Option<(u64, Arc<Vec<u8>>)>,
    /// What was last sent to an external speaker screen, for which song token.
    speaker_shown: Option<(u64, String)>,
    /// The enabled plugins, running.
    plugins: plugins::Plugins,
    /// The ids of the enabled plugins, kept in the settings.
    enabled_plugins: Vec<String>,
    /// Debounce disk writes while dragging sliders in desktop lyrics style controls.
    desktop_save_after: Option<Instant>,
    /// What the plugin market lists.
    listings: Vec<plugins::Listing>,
    /// The overlays plugins put up, to take down with them.
    plugin_overlays: std::collections::HashSet<String>,
    /// Transient in-memory desktop lyric color overrides from running plugins (last writer wins).
    desktop_lyric_colors: Vec<(String, Option<i64>, Option<i64>)>,
    /// How many beats the plugins heard of.
    beats_told: u32,
    /// When the plugins last heard the music.
    plugins_heard: Instant,
    /// When visual animation plugins last received a frame tick.
    plugins_framed: Instant,
    /// Monotonic origin for plugin animation frame timestamps.
    plugins_started: Instant,
    /// Cached system taskbar theme (`true` = light taskbar, `false` = dark).
    taskbar_light: bool,
    /// When the system taskbar theme was last polled for running plugins.
    taskbar_theme_checked: Instant,
    /// What was played, the latest first.
    history: Vec<Entry>,
    /// What was listened to, for the account's record on NetEase.
    listens: listens::Listens,
    /// What the account listened to most, of all time and this week.
    top_all: Vec<Song>,
    top_week: Vec<Song>,
    /// Resolved annual listening report URLs keyed by year.
    report_urls: HashMap<i64, String>,
    /// Where playback stands, kept for the next launch.
    resume: resume::Resume,
    /// Opened with the song left last time: how far it was, until it plays.
    left_at: Option<f64>,
    /// Where to go once the song that is starting has loaded.
    start_at: Option<f64>,
    /// The playlist the queue was started from; 0 for any other list.
    queue_list: i64,
    /// When the listening reports were last sent.
    reported_at: Instant,
    /// What played before the heart mode: the queue and its playlist.
    before_heart: Option<(Vec<Song>, i64)>,
    /// The heart mode asked NetEase for songs, and has some.
    heart_asking: bool,
    heart_filled: bool,
    /// A heart-mode seed waiting for the account's playlists to load.
    heart_pending: Option<i64>,
    fm_asking: bool,
    /// What comes back starts the roaming, rather than going on with it.
    fm_starting: bool,
    /// The next song was asked for before NetEase sent any.
    fm_waiting: bool,
    /// It may start by itself, once, as the app opens.
    fm_on_start_due: bool,
    /// Where a seek is going, and when it was asked.
    seeking: Option<(f64, Instant)>,
    /// The room listened together in.
    room: Option<together::Room>,
    /// Its reports, sent in order by a task of their own.
    room_reports: Option<mpsc::UnboundedSender<together::Report>>,
    /// The room was asked for its state.
    room_reading: bool,
    /// What happens now comes from the room: it is not reported back.
    following: bool,
    /// Where the room's song should be once it has started here.
    room_pending: Option<(u64, together::Command, i64)>,
    /// The song ended and the other side moves the room on.
    room_song_ended: Option<Instant>,
    /// A playlist to play once its songs arrive.
    play_opened: Option<i64>,
    /// The songs the modules list: today's songs, what a search found in
    /// NetEase and in the local music.
    daily: Vec<Song>,
    results: Vec<Song>,
    local_results: Vec<Song>,
    /// Detail stacks for the base pages and any full-screen overlay above them.
    details: DetailStacks,
    /// Whether the shell is currently showing the Library page.
    on_library_page: bool,
    /// Whether `details.base` currently holds the default playlist pinned to the Library page.
    base_is_default_library: bool,
    /// Default playlist whose background preload failed off-Library (retried on entering Library).
    default_library_bg_failed: Option<i64>,
    /// Local files are being matched with NetEase in the background.
    auto_matching: bool,
    /// A scan is reading the folders; another was asked for meanwhile.
    scanning: bool,
    scan_again: bool,
    /// When the library was last shown while a scan reads.
    shown_at: Instant,
    /// The playlists opened before, by the account and the list (bounded LRU).
    kept: Arc<Mutex<playlist::PlaylistLru>>,
    /// Active background task loading the open playlist, aborted on switch or close.
    open_task: Option<JoinHandle<()>>,
    /// Generation counter for playlist opens so late messages from aborted tasks are dropped.
    open_generation: u64,
    /// Playlist whose background load was interrupted before completion, reloaded if returned to.
    open_incomplete: Option<i64>,
    /// All track ids reported by the open playlist's `outline()`, used while batches stream in.
    opened_track_ids: HashSet<i64>,
    /// Queued `(playlist_id, song_id)` locate request waiting for streaming batches or final sort.
    pending_playlist_locate: Option<(i64, i64)>,
    /// Last located `(playlist_id, song_id, row_index)` so repeated clicks cycle duplicate tracks.
    last_playlist_locate: Option<(i64, i64, i64)>,
    /// Playlists whose cached tracks changed locally and must diff on next open.
    dirty_playlists: std::collections::HashSet<(i64, i64)>,
    /// Last observed `(available, status)` from `bern::web_ui`.
    web_ui_observed: (bool, bern::web_ui::Status),
    /// Short grace window after requesting `bern::window::open("mini")` so
    /// `tick()` does not flip `mini_window` back to false before the UI thread
    /// registers the newly opened window.
    mini_opening_until: Option<Instant>,
    /// Last observed open state of the primary `main` window so transient toasts
    /// are cleared as soon as `main` closes and never replay on reopen.
    main_window_open: bool,
    /// Currently active transient toast token and the instant it expires once
    /// its on-screen display and exit fade have finished.
    active_toast: Option<(ActiveToast, Instant)>,
    /// System-installed font family names enumerated lazily when font settings open.
    system_fonts: Vec<String>,
    system_fonts_loaded: bool,
    system_fonts_loading: bool,
    /// Last observed host UI language tag so the "Follow System" font option stays localized.
    ui_lang_observed: String,
    /// Active sleep timer (countdown or pause at end of the current track).
    sleep_timer: SleepTimer,
    /// Lazy-loading gates for cold-start memory reduction.
    library_loaded: bool,
    initial_rescan_done: bool,
    downloaded_loaded: bool,
    history_loaded: bool,
    listens_loaded: bool,
    /// Becomes true on first actual playback so SMTC / MediaPlayer is not
    /// initialized while idle on cold start.
    now_playing_active: bool,
    /// Deferred lyrics / panel load for a paused track restored by `open_left()`.
    left_lyrics_pending: bool,
    left_panel_pending: bool,
    /// Deferred queue cover prefetch while still in cold-start restored state.
    queue_covers_pending: bool,
    /// Deferred online account verification when launching on an offline/local page.
    account_sync_pending: bool,
    /// Deferred fetch of the account's playlist list (`limit=100`).
    playlists_pending: bool,
    /// User or feature has requested playlists in this session.
    playlists_requested: bool,
    /// Latest update metadata discovered from mirror / GitHub.
    update_release: Option<update::Release>,
    /// Verified local path of the downloaded update package.
    update_downloaded_path: Option<PathBuf>,
    /// Cancellation flag for an active update download.
    update_download_cancel: Option<Arc<AtomicBool>>,
    /// Generation guard so cancelled download tasks drop late events.
    update_download_gen: u64,
}

pub struct PlaylistBatch {
    id: i64,
    generation: u64,
    info: Value,
    songs: Vec<Song>,
    total: usize,
    replace_all: bool,
    first_screen: bool,
    finished: bool,
    presorted: bool,
    start_order: SongOrder,
    start_reversed: bool,
    canonical: Option<Vec<Song>>,
    changed: i64,
}

fn parse_web_ui_port(raw: &str) -> Result<(u16, String), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok((0, String::new()));
    }
    if trimmed == "0" {
        return Ok((0, "0".into()));
    }
    if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err("端口需为 1–65535 的数字，或留空自动分配".into());
    }
    match trimmed.parse::<u16>() {
        Ok(0) => Ok((0, "0".into())),
        Ok(port) => Ok((port, port.to_string())),
        Err(_) => Err("端口需为 1–65535 的数字，或留空自动分配".into()),
    }
}

fn lan_web_ui_url(port: u16) -> String {
    let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") else {
        return String::new();
    };
    if socket.connect("8.8.8.8:80").is_err() {
        return String::new();
    }
    let Ok(std::net::SocketAddr::V4(addr)) = socket.local_addr() else {
        return String::new();
    };
    let ip = *addr.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        return String::new();
    }
    format!("http://{ip}:{port}/")
}

fn sync_web_ui_state(shared: &Shared, available: bool, status: &bern::web_ui::Status) {
    if !available {
        shared.update(|s| {
            s.web_ui_available = false;
            s.web_ui_running = false;
            s.web_ui_local_url.clear();
            s.web_ui_lan_url.clear();
            s.web_ui_qr = MediaSource::new("");
            s.web_ui_can_open = false;
            s.web_ui_error.clear();
        });
        return;
    }
    match status {
        bern::web_ui::Status::Running { port } => {
            let local_url = format!("http://127.0.0.1:{port}/");
            let lan_url = lan_web_ui_url(*port);
            let qr_url = if lan_url.is_empty() {
                local_url.as_str()
            } else {
                lan_url.as_str()
            };
            let qr = store::web_ui_qr_png(qr_url)
                .map(|path| MediaSource::file(&path))
                .unwrap_or_else(|_| MediaSource::new(""));
            let can_open = bern::platform::can_open_local_http(&local_url);
            shared.update(|s| {
                s.web_ui_available = true;
                s.web_ui_running = true;
                s.web_ui_local_url = local_url;
                s.web_ui_lan_url = lan_url;
                s.web_ui_qr = qr;
                s.web_ui_can_open = can_open;
                s.web_ui_error.clear();
            });
        }
        bern::web_ui::Status::Failed(err) => {
            let err = err.clone();
            shared.update(|s| {
                s.web_ui_available = true;
                s.web_ui_running = false;
                s.web_ui_local_url.clear();
                s.web_ui_lan_url.clear();
                s.web_ui_qr = MediaSource::new("");
                s.web_ui_can_open = false;
                s.web_ui_error = err;
            });
        }
        bern::web_ui::Status::Stopped => {
            shared.update(|s| {
                s.web_ui_available = true;
                s.web_ui_running = false;
                s.web_ui_local_url.clear();
                s.web_ui_lan_url.clear();
                s.web_ui_qr = MediaSource::new("");
                s.web_ui_can_open = false;
                s.web_ui_error.clear();
            });
        }
    }
}

fn apply_web_ui(shared: &Shared) -> bern::web_ui::Status {
    let available = bern::web_ui::available();
    let (enabled, port_raw) = shared.read(|s| (s.web_ui_enabled, s.web_ui_port.clone()));
    if enabled {
        match parse_web_ui_port(&port_raw) {
            Ok((port, _)) => {
                if !matches!(
                    bern::web_ui::status(),
                    bern::web_ui::Status::Running { port: active } if active == port
                ) {
                    bern::web_ui::set(Some(bern::web_ui::Options { port, routes: None }));
                }
            }
            Err(err) => {
                bern::web_ui::set(None);
                let status = bern::web_ui::Status::Failed(err);
                sync_web_ui_state(shared, available, &status);
                return status;
            }
        }
    } else {
        bern::web_ui::set(None);
    }
    let status = bern::web_ui::status();
    sync_web_ui_state(shared, available, &status);
    status
}

/// Detail stacks for the base pages and a full-screen overlay (such as phone
/// search) sitting over them, so opening an overlay from a subpage starts
/// clean without discarding the subpage underneath.
#[derive(Default)]
struct DetailStacks {
    base: Vec<(Detail, i64)>,
    overlay: Vec<(Detail, i64)>,
    overlay_active: bool,
}

impl DetailStacks {
    fn base_detail(&self) -> Detail {
        self.base.last().map_or(Detail::Page, |(kind, _)| kind.clone())
    }

    fn overlay_detail(&self) -> Detail {
        self.overlay.last().map_or(Detail::Page, |(kind, _)| kind.clone())
    }

    /// The entry whose payload should be loaded in shared state: the overlay's
    /// top while the overlay has pushed a detail, otherwise the page's top.
    fn active_top(&self) -> Option<(Detail, i64)> {
        if self.overlay_active && !self.overlay.is_empty() {
            self.overlay.last().cloned()
        } else {
            self.base.last().cloned()
        }
    }

    fn push(&mut self, kind: Detail, id: i64) {
        let target = if self.overlay_active { &mut self.overlay } else { &mut self.base };
        if target.last() != Some(&(kind.clone(), id)) {
            target.push((kind, id));
        }
    }

    fn pop(&mut self) -> bool {
        if self.overlay_active {
            self.overlay.pop().is_some()
        } else {
            self.base.pop().is_some()
        }
    }

    fn set_overlay(&mut self, active: bool) -> bool {
        if self.overlay_active == active {
            return false;
        }
        self.overlay_active = active;
        self.overlay.clear();
        true
    }

    fn clear(&mut self) {
        self.base.clear();
        self.overlay.clear();
    }

    fn remove_kind(&mut self, kind: &Detail) {
        self.base.retain(|(entry, _)| entry != kind);
        self.overlay.retain(|(entry, _)| entry != kind);
    }
}

/// The NetEase song a local file is.
pub struct Found {
    id: i64,
    album: i64,
    artist: i64,
    cover: String,
}

/// A song in the play history.
struct Entry {
    song: Song,
    /// When it last played, in milliseconds since 1970.
    at: i64,
    plays: i64,
}

/// How many songs the play history keeps.
const HISTORY: usize = 200;
/// How close to a seek's target the player must say it is, and how long it
/// is waited for.
const SEEK_ARRIVED: f64 = 3.0;
const SEEK_WAIT: Duration = Duration::from_secs(20);
/// How long after a song ended the side that follows waits to be moved on.
const ROOM_MOVES_ON: Duration = Duration::from_secs(3);
/// How long transient `Toast` state stays set (3s visible plus buffer for the
/// exit fade across backends) before being cleared so a recreated `main`
/// window never replays an already-shown notice.
const TOAST_TTL: Duration = Duration::from_secs(4);
/// Where NetEase's macOS desktop client reports playback logs: the legacy web
/// `weapi/feedback/weblog` channel returns HTTP 200 while silently dropping
/// play counts and listening duration. Sending desktop `eapi` logs with an
/// `os=osx` identity updates recent plays, rankings and listening duration.
const LOG_DOMAIN: &str = "https://clientlog.music.163.com";
const LOG_PATH: &str = "/api/feedback/weblog";
const LOG_PROFILE: &str = "os=osx; appver=2.3.18.1000; osver=15.0; channel=netease; versioncode=1000";
const LOG_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) NeteaseMusic/2.3.18";
/// How soon listening reports that could not be sent are tried again.
const REPORT_AGAIN: Duration = Duration::from_secs(300);

fn now_ms() -> i64 {
    chrono::Local::now().timestamp_millis()
}

/// When a song was played, as the history shows it: the time today, the
/// day before as yesterday, the date before that.
fn when(at: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(time) = Local.timestamp_millis_opt(at).single() else { return String::new() };
    let today = Local::now().date_naive();
    let day = time.date_naive();
    if day == today {
        time.format("%H:%M").to_string()
    } else if Some(day) == today.pred_opt() {
        format!("昨天 {}", time.format("%H:%M"))
    } else if day.year() == today.year() {
        time.format("%m-%d").to_string()
    } else {
        time.format("%Y-%m-%d").to_string()
    }
}

pub async fn run(
    mut receive: mpsc::UnboundedReceiver<Job>,
    jobs: mpsc::UnboundedSender<Job>,
    state: Arc<Mutex<SharedState>>,
    changed: Arc<AtomicBool>,
    waker: Option<Waker>,
) {
    audio::cleanup_stream_cache();
    song_cache::cleanup_at_startup();
    let shared = Shared { state, waker, changed };
    let opens_links = bern::platform::can_open_https(BERN_HOMEPAGE);
    let github_links = bern::platform::can_open_https(update::GITHUB_REPO_URL);
    let external_ai_available = bern::external_ai::available();
    let web_ui_available = bern::web_ui::available();
    let saved_custom_fonts = shared.read(|s| s.custom_fonts.clone());
    let init_fonts = fonts::initialize_custom(&saved_custom_fonts);
    let ui_lang_observed = bern::platform::ui_language();
    shared.update(|s| {
        s.bern_link_supported = opens_links;
        s.github_link_supported = github_links;
        s.external_ai_available = external_ai_available;
        s.desktop_style_supported = bern::overlay::supported();
        s.desktop_lyrics_supported = bern::overlay::supported();
        s.web_ui_available = web_ui_available;
        s.fonts_available = init_fonts.fonts_available;
        s.custom_fonts = init_fonts.custom_fonts;
        s.has_custom_fonts = !s.custom_fonts.is_empty();
        s.font_options = fonts::build_options(
            &s.custom_fonts,
            &[],
            &[&s.ui_font, &s.lyric_font, &s.track_font],
        );
        if init_fonts.cleaned {
            save_settings(s);
        }
    });
    if shared.read(|s| s.web_ui_enabled) {
        apply_web_ui(&shared);
    }
    let web_ui_observed = (bern::web_ui::available(), bern::web_ui::status());
    let (volume, exclusive) = shared.read(|s| (s.volume, s.usb_exclusive));
    let accounts_vault = PRELOADED_ACCOUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .unwrap_or_else(accounts::AccountVault::load);
    let preloaded_library = PRELOADED_LIBRARY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let preloaded_downloaded = PRELOADED_DOWNLOADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let cookie = if let Some(active) = accounts_vault.active() {
        if store::cookie().as_deref() != Some(active.cookie.as_str()) {
            let _ = store::save_cookie(&active.cookie);
        }
        enji_kit::set_cookie(Some(active.cookie.clone()));
        Some(active.cookie.clone())
    } else {
        store::cookie()
    };
    let initial_uid = if shared.read(|s| s.netease) {
        accounts_vault.active().map_or(0, |a| a.uid)
    } else {
        0
    };
    let library_loaded = preloaded_library.is_some();
    let initial_library = preloaded_library.unwrap_or_default();
    let downloaded_loaded = preloaded_downloaded.is_some();
    let initial_downloaded = preloaded_downloaded.unwrap_or_default();
    let mut worker = Worker {
        http: OnceLock::new(),
        jobs,
        shared,
        audio: Audio::start((volume / 100.0) as f32, exclusive),
        normalization: Normalization::load(),
        queue_revision: 0,
        lyrics_revision: 0,
        menu_playback: None,
        uid: initial_uid,
        accounts: accounts_vault,
        adding_account: false,
        profile_gender: 0,
        profile_birthday: -1,
        profile_province: 110000,
        profile_city: 110101,
        signing_in: None,
        queue: Vec::new(),
        at: 0,
        token: 0,
        counted: 0,
        failures: 0,
        lines: Vec::new(),
        position: 0.0,
        paused: false,
        stream: None,
        local_reader: None,
        local_reader_tx: None,
        scrolling: false,
        scrolled_at: Instant::now(),
        shuffle: Shuffle::default(),
        play_next_count: 0,
        comments_for: 0,
        comments_page: 0,
        details_for: 0,
        comments_generation: 0,
        details_generation: 0,
        album_comments_for: 0,
        album_comments_page: 0,
        album_comments_generation: 0,
        album_sub_generation: 0,
        liked: Default::default(),
        local_playlists: crate::playlists::LocalPlaylists::load(),
        unmuted: if volume >= 1.0 { volume } else { 80.0 },
        library: initial_library,
        downloaded: initial_downloaded,
        now_artwork: None,
        speaker_shown: None,
        plugins: plugins::Plugins::default(),
        enabled_plugins: store::settings()["plugins"]
            .as_array()
            .map(|ids| ids.iter().filter_map(|id| id.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        desktop_save_after: None,
        listings: Vec::new(),
        plugin_overlays: std::collections::HashSet::new(),
        desktop_lyric_colors: Vec::new(),
        beats_told: 0,
        plugins_heard: Instant::now(),
        plugins_framed: Instant::now(),
        plugins_started: Instant::now(),
        taskbar_light: bern::overlay::taskbar_light(),
        taskbar_theme_checked: Instant::now(),
        history: Vec::new(),
        listens: listens::Listens::default(),
        top_all: Vec::new(),
        top_week: Vec::new(),
        report_urls: HashMap::new(),
        resume: resume::Resume::default(),
        left_at: None,
        start_at: None,
        queue_list: 0,
        reported_at: Instant::now(),
        before_heart: None,
        heart_asking: false,
        heart_filled: false,
        heart_pending: None,
        fm_asking: false,
        fm_starting: false,
        fm_waiting: false,
        fm_on_start_due: true,
        seeking: None,
        room: None,
        room_reports: None,
        room_reading: false,
        following: false,
        room_pending: None,
        room_song_ended: None,
        play_opened: None,
        daily: Vec::new(),
        results: Vec::new(),
        local_results: Vec::new(),
        details: DetailStacks::default(),
        on_library_page: false,
        base_is_default_library: false,
        default_library_bg_failed: None,
        auto_matching: false,
        scanning: false,
        scan_again: false,
        shown_at: Instant::now(),
        kept: Default::default(),
        open_task: None,
        open_generation: 0,
        open_incomplete: None,
        opened_track_ids: HashSet::new(),
        pending_playlist_locate: None,
        last_playlist_locate: None,
        dirty_playlists: Default::default(),
        web_ui_observed,
        mini_opening_until: None,
        main_window_open: bern::window::is_open(MAIN_WINDOW_ID),
        active_toast: None,
        system_fonts: Vec::new(),
        system_fonts_loaded: false,
        system_fonts_loading: false,
        ui_lang_observed,
        sleep_timer: SleepTimer::Off,
        library_loaded,
        initial_rescan_done: false,
        downloaded_loaded,
        history_loaded: false,
        listens_loaded: false,
        now_playing_active: false,
        left_lyrics_pending: false,
        left_panel_pending: false,
        queue_covers_pending: false,
        account_sync_pending: false,
        playlists_pending: false,
        playlists_requested: false,
        update_release: None,
        update_downloaded_path: None,
        update_download_cancel: None,
        update_download_gen: 0,
    };
    if worker.shared.read(|s| s.accounts.is_empty() && !worker.accounts.accounts.is_empty()) {
        worker.publish_accounts();
    }
    if worker.uid > 0 && worker.shared.read(|s| s.netease && s.login != Login::In)
        && let Some(active) = worker.accounts.active().cloned()
    {
        worker.shared.update(|s| {
            s.login = Login::In;
            s.nickname = active.nickname;
            s.avatar = convert::cover(&active.avatar, 160);
            s.account_scroll_key = scroll_key("account", active.uid);
        });
    }
    worker.publish_local_playlists();
    worker.open_left();
    if worker.configured_default_playlist().is_some_and(crate::playlists::is_local) {
        worker.ensure_background_default_library();
    }
    let netease_on = worker.shared.read(|s| s.netease);
    let start_local = starts_on_local_page(netease_on);
    let needs_local_now = start_local
        || worker.queue.get(worker.at).is_some_and(|song| !song.file.is_empty());
    if needs_local_now {
        worker.ensure_library(false);
    }
    worker.start_plugins();
    if cookie.is_some() && netease_on {
        let defer_online = start_local
            && !worker.shared.read(|s| s.fm_on_start)
            && worker.accounts.active().is_some();
        if defer_online {
            worker.account_sync_pending = true;
            worker.playlists_pending = true;
        } else {
            worker.fetch_account(false);
            if worker.uid > 0 {
                worker.ensure_background_default_library();
            }
        }
    } else if worker.in_heart_mode() {
        worker.set_mode(PlayMode::RepeatAll);
    }
    if worker.shared.read(|s| s.auto_check_updates) {
        let http = worker.http().clone();
        let jobs = worker.jobs.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let result = update::fetch_latest(&http, env!("CARGO_PKG_VERSION")).await;
            let _ = jobs.send(Job::UpdateChecked {
                silent: true,
                result,
            });
        });
    }
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    // Plugins hear the music's loudness and answer more often than that:
    // often enough for a pulse to land on the beat.
    let mut quick = tokio::time::interval(Duration::from_millis(25));
    let mut words = tokio::time::interval(Duration::from_millis(40));
    loop {
        tokio::select! {
            job = receive.recv() => match job {
                Some(job) => worker.handle(job),
                None => break,
            },
            _ = tick.tick() => worker.tick(),
            _ = quick.tick(), if !worker.plugins.is_empty() => worker.plugin_tick(),
            _ = words.tick(), if worker.lines.iter().any(|line| !line.words.is_empty()) => worker.word_tick(),
        }
    }
    enji_kit::store::flush();
}

/// How far the song's place may stray from the clock of the sung words
/// before they are told: the place itself only moves every few hundredths.
const CLOCK_SLACK: f64 = 0.15;

fn unix_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

/// How often plugins hear the music's loudness between beats.
const HEARD_EVERY: Duration = Duration::from_millis(100);
/// Cadence for visual animation frames delivered to opted-in overlay plugins (~40 fps).
const FRAME_EVERY: Duration = Duration::from_millis(24);

/// How far through a song `position` is, in steps a slider shows: a finer
/// change would only have the screen laid out again.
fn progress_at(position: f64, length: f64) -> f64 {
    if length > 0.0 {
        ((position / length).clamp(0.0, 1.0) * 500.0).round() / 500.0
    } else {
        0.0
    }
}

fn param(value: impl ToString) -> String {
    value.to_string()
}

impl Worker {
    fn handle(&mut self, job: Job) {
        match job {
            Job::Refresh => {
                self.playlists_requested = true;
                self.ensure_online();
                if !self.account_sync_pending {
                    self.playlists_pending = false;
                    self.refresh();
                }
            }
            Job::SignIn => {
                if self.shared.read(|s| s.login != Login::In) {
                    self.show_code();
                }
            }
            Job::AddAccount => {
                self.adding_account = true;
                self.show_code();
            }
            Job::CancelSignIn => {
                if let Some(task) = self.signing_in.take() {
                    task.abort();
                }
                let restore_online = self.adding_account && self.uid > 0;
                self.adding_account = false;
                self.shared.update(|s| {
                    s.login = if restore_online { Login::In } else { Login::Out };
                });
            }
            Job::SaveCode => self.save_code(),
            Job::SwitchAccount(uid) => {
                if uid <= 0 || uid == self.uid {
                    return;
                }
                let Some(target) = self.accounts.set_active(uid).cloned() else {
                    return;
                };
                if let Err(e) = self.accounts.save() {
                    self.shared.fail(format!("无法保存账号列表：{e}"));
                }
                self.activate_stored_account(target, true);
            }
            Job::RemoveAccount(uid) => {
                if uid <= 0 {
                    return;
                }
                let was_active = self.uid == uid || self.accounts.active_uid == uid;
                let next = self.accounts.remove(uid);
                let _ = self.accounts.save();
                if !was_active {
                    self.publish_accounts();
                } else if let Some(next_account) = next {
                    self.activate_stored_account(next_account, false);
                } else {
                    self.complete_sign_out();
                }
            }
            Job::SignOut => {
                if self.uid > 0 {
                    let next = self.accounts.remove(self.uid);
                    let _ = self.accounts.save();
                    if let Some(next_account) = next {
                        self.activate_stored_account(next_account, false);
                    } else {
                        self.complete_sign_out();
                    }
                } else {
                    self.complete_sign_out();
                }
            }
            Job::SignedIn(cookie) => {
                if let Err(e) = store::save_cookie(&cookie) {
                    self.shared.fail(format!("无法保存登录状态：{e}"));
                }
                self.signing_in = None;
                self.adding_account = false;
                enji_kit::set_cookie(Some(cookie));
                // Signing in is not the app opening.
                self.fm_on_start_due = false;
                self.reset_account_session();
                self.fetch_account(true);
            }
            Job::Account { uid, nickname, avatar, cookie } => {
                self.uid = uid;
                self.account_sync_pending = false;
                let active_cookie = cookie.or_else(store::cookie).unwrap_or_default();
                if self.accounts.upsert(uid, nickname, avatar, active_cookie, true) {
                    let _ = self.accounts.save();
                }
                self.publish_accounts();
                self.shared.update(|s| s.account_scroll_key = scroll_key("account", uid));
                if std::mem::take(&mut self.fm_on_start_due) && self.shared.read(|s| s.fm_on_start && s.netease) {
                    self.shared.update(|s| s.fm_opened += 1);
                    self.start_fm();
                }
                if self.on_library_page || self.playlists_requested || self.in_heart_mode() || self.heart_pending.is_some() {
                    self.playlists_pending = false;
                    self.refresh();
                } else {
                    self.playlists_pending = true;
                }
                self.load_likes();
                self.load_plays();
                self.report_listens();
                self.find_room();
                if matches!(self.details.active_top(), Some((Detail::Account, _))) {
                    self.load_profile();
                }
                if self.details.base.is_empty()
                    && !self.details.overlay_active
                    && let Some(id) = self.configured_default_playlist()
                {
                    self.open_default_library(id);
                }
                self.show_now_playing(None);
            }
            Job::BeginEditProfile => {
                if self.uid <= 0 {
                    return;
                }
                let gender = self.profile_gender;
                self.shared.update(|s| {
                    s.profile_edit_open = true;
                    s.profile_gender = gender;
                    if !s.account_busy {
                        s.account_notice.clear();
                    }
                });
            }
            Job::CancelEditProfile => {
                self.shared.update(|s| s.profile_edit_open = false);
            }
            Job::UpdateProfile { nickname, signature, gender } => {
                self.update_profile(nickname, signature, gender);
            }
            Job::ProfileUpdated(result) => match result {
                Ok((nickname, signature, gender)) => {
                    self.profile_gender = gender;
                    if self.accounts.update_profile_meta(self.uid, Some(&nickname), None) {
                        let _ = self.accounts.save();
                        self.publish_accounts();
                    }
                    self.shared.update(|s| {
                        s.account_busy = false;
                        s.profile_edit_open = false;
                        s.nickname = nickname;
                        s.profile_gender = gender;
                        if let Some(profile) = s.profile.as_mut() {
                            profile.signature = signature;
                        }
                        s.account_notice = "资料已保存".into();
                    });
                }
                Err(message) => {
                    self.shared.update(|s| {
                        s.account_busy = false;
                        s.account_notice = message;
                    });
                }
            },
            Job::UploadAvatar(url) => self.upload_avatar(url),
            Job::AvatarUploaded(result) => match result {
                Ok(animated) => {
                    let notice = if animated { "动态头像已更新" } else { "头像已更新" };
                    self.shared.update(|s| {
                        s.account_busy = false;
                        s.account_notice = notice.into();
                    });
                    self.fetch_account(false);
                    if matches!(self.details.active_top(), Some((Detail::Account, _))) {
                        self.load_profile();
                    }
                }
                Err(message) => {
                    self.shared.update(|s| {
                        s.account_busy = false;
                        s.account_notice = message;
                    });
                }
            },
            Job::BeginEditPlaylist => {
                if !self.shared.read(|s| s.opened_owned && s.opened.is_some()) {
                    return;
                }
                self.shared.update(|s| {
                    s.playlist_edit_open = true;
                    if !s.playlist_edit_busy {
                        s.playlist_edit_notice.clear();
                    }
                });
            }
            Job::CancelEditPlaylist => {
                self.shared.update(|s| s.playlist_edit_open = false);
            }
            Job::UpdatePlaylistInfo { id, name, description } => {
                self.update_playlist_info(id, name, description);
            }
            Job::PlaylistInfoUpdated { id, result } => match result {
                Ok((name, description)) => {
                    if let Some(entry) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&(self.uid, id)) {
                        if let Some(obj) = entry.info.as_object_mut() {
                            obj.insert("name".into(), Value::String(name.clone()));
                            obj.insert("description".into(), Value::String(description.clone()));
                        }
                    }
                    self.shared.update(|s| {
                        s.playlist_edit_busy = false;
                        s.playlist_edit_open = false;
                        s.playlist_edit_notice.clear();
                        if let Some(opened) = s.opened.as_mut() {
                            if opened.id == id {
                                opened.name = name.clone();
                                s.opened_description = description;
                            }
                        }
                        if let Some(listed) = s.mine.iter_mut().find(|p| p.id == id) {
                            listed.name = name;
                            sort_playlists(s);
                        }
                    });
                    self.shared.tell("歌单信息已更新");
                    self.refresh_playlists();
                }
                Err(message) => {
                    self.shared.update(|s| {
                        s.playlist_edit_busy = false;
                        s.playlist_edit_notice = message;
                    });
                }
            },
            Job::UploadPlaylistCover(url) => self.upload_playlist_cover(url),
            Job::LocalPlaylistCoverSaved { id, result } => match result {
                Ok(cover_url) => {
                    if self.local_playlists.set_cover(id, cover_url).is_some() {
                        self.publish_local_playlists();
                        self.refresh_opened_local_playlist(id);
                    }
                    self.shared.update(|s| {
                        s.playlist_edit_busy = false;
                        s.playlist_edit_notice = "歌单封面已更新".into();
                    });
                }
                Err(message) => {
                    self.shared.update(|s| {
                        s.playlist_edit_busy = false;
                        s.playlist_edit_notice = message;
                    });
                }
            },
            Job::PlaylistCoverUploaded { id, result } => match result {
                Ok(animated) => {
                    let notice = if animated { "动态歌单封面已更新" } else { "歌单封面已更新" };
                    self.shared.update(|s| {
                        s.playlist_edit_busy = false;
                        s.playlist_edit_notice = notice.into();
                    });
                    self.refresh_playlists();
                    if self.shared.read(|s| s.opened.as_ref().is_some_and(|p| p.id == id)) {
                        self.open(id, None);
                    }
                }
                Err(message) => {
                    self.shared.update(|s| {
                        s.playlist_edit_busy = false;
                        s.playlist_edit_notice = message;
                    });
                }
            },
            Job::AccountExpired => {
                self.uid = 0;
                self.heart_pending = None;
                self.shared.update(|s| s.member = false);
                if self.in_heart_mode() {
                    self.set_mode(PlayMode::RepeatAll);
                }
                if self.base_is_default_library
                    && !self
                        .details
                        .base
                        .first()
                        .is_some_and(|(kind, id)| *kind == Detail::Playlist && crate::playlists::is_local(*id))
                {
                    self.base_is_default_library = false;
                    self.default_library_bg_failed = None;
                    self.details.base.clear();
                    self.sync_details();
                }
                self.publish_accounts();
                self.sync_current_liked();
            }
            Job::PlaylistsRefreshed => {
                if self.in_heart_mode() {
                    if let Some(seed) = self.heart_pending.take() {
                        if self.heart_pid() > 0 {
                            self.ask_heart(seed);
                        }
                    }
                }
            }
            Job::AlbumsRefreshed { uid, albums } => {
                if self.uid == uid && self.shared.read(|s| s.netease && s.login == Login::In) {
                    self.shared.update(|s| {
                        s.has_collected_albums = !albums.is_empty();
                        s.collected_albums = albums;
                    });
                }
            }
            Job::Counted => self.show_counts(),
            Job::SetReportListening(on) => {
                self.shared.update(|s| {
                    s.report_listening = on;
                    save_settings(s);
                });
                if on {
                    self.report_listens();
                } else if self.listens_loaded || enji_kit::store::dir().join("listens.json").is_file() {
                    self.listens_loaded = true;
                    self.listens.forget();
                }
            }
            Job::Reported(taken) => {
                self.listens.sent(taken);
                // More may wait than one request carries.
                if taken {
                    self.report_listens();
                }
            }
            Job::Liked(ids) => {
                self.liked = ids.into_iter().collect();
                self.sync_current_liked();
            }
            Job::ToggleLike => self.toggle_like(),
            Job::Shuffle(source) => self.shuffle_source(source),
            Job::PlayFiltered(source, keyword, shuffle) => {
                self.play_filtered(source, keyword, shuffle);
            }
            Job::Open(id) => {
                if !crate::playlists::is_local(id) {
                    self.ensure_online();
                }
                self.push(Detail::Playlist, id);
                self.open(id, None);
            }
            Job::Show(list) => {
                if !crate::playlists::is_local(list.id) {
                    self.ensure_online();
                }
                self.push(Detail::Playlist, list.id);
                self.open(list.id, Some(list));
            }
            Job::OpenAlbum(id) => {
                if id <= 0 {
                    return;
                }
                self.ensure_online();
                self.cancel_open_for_leave();
                self.push(Detail::Album, id);
                self.shared.update(|s| {
                    s.artist_picker_open = false;
                    s.detail_nav_tick = s.detail_nav_tick.wrapping_add(1);
                });
                self.load_album(id);
            }
            Job::OpenArtist(id) => {
                if id <= 0 {
                    return;
                }
                self.ensure_online();
                self.cancel_open_for_leave();
                self.push(Detail::Artist, id);
                self.shared.update(|s| {
                    s.artist_picker_open = false;
                    s.detail_nav_tick = s.detail_nav_tick.wrapping_add(1);
                });
                self.load_artist(id);
            }
            Job::ToggleAlbumSubscribe => self.toggle_album_subscribe(),
            Job::AlbumSubFinished { id, generation, want, ok, message } => {
                let current_req = generation == self.album_sub_generation
                    && self.shared.read(|s| s.album.as_ref().is_some_and(|a| a.id == id));
                if ok {
                    if current_req {
                        self.shared.update(|s| {
                            s.album_subscribed = want;
                            s.album_sub_busy = false;
                        });
                    }
                    self.refresh_albums();
                    self.shared.tell(if want { "已收藏专辑" } else { "已取消收藏专辑" });
                } else {
                    if current_req {
                        self.shared.update(|s| {
                            s.album_subscribed = !want;
                            s.album_sub_busy = false;
                        });
                    }
                    self.shared.fail(message.unwrap_or_else(|| {
                        if want { "收藏专辑失败" } else { "取消收藏专辑失败" }.to_string()
                    }));
                }
            }
            Job::OpenAlbumComments => self.open_album_comments(),
            Job::CloseAlbumComments => self.shared.update(|s| s.album_comments_open = false),
            Job::MoreAlbumComments => {
                let album = self.shared.read(|s| {
                    (s.netease
                        && s.album_comments_open
                        && !s.album_comments_loading
                        && s.album_comments_more)
                        .then(|| s.album.as_ref().map(|a| a.id))
                        .flatten()
                });
                if let Some(album) = album.filter(|album| *album > 0 && *album == self.album_comments_for) {
                    self.load_album_comments(album, self.album_comments_page + 1);
                }
            }
            Job::AlbumCommentsLoaded { album, generation, page, result } => {
                let current = generation == self.album_comments_generation
                    && self.shared.read(|s| {
                        s.netease && s.album.as_ref().is_some_and(|a| a.id == album)
                    });
                if !current {
                    return;
                }
                match result {
                    Ok(data) => {
                        self.album_comments_page = page;
                        self.shared.update(|s| {
                            let more: Vec<_> = data["comments"]
                                .as_array()
                                .map(|all| all.iter().map(convert::comment).collect())
                                .unwrap_or_default();
                            if page == 1 {
                                s.album_comments = more;
                            } else {
                                s.album_comments.extend(more);
                            }
                            s.album_has_comments = !s.album_comments.is_empty();
                            s.album_comments_total = data["totalCount"]
                                .as_i64()
                                .unwrap_or(s.album_comments.len() as i64);
                            s.album_comments_more = data["hasMore"].as_bool().unwrap_or(false);
                            s.album_comments_loading = false;
                        });
                    }
                    Err(message) => {
                        if page == 1 {
                            self.album_comments_for = 0;
                        }
                        self.shared.update(|s| s.album_comments_loading = false);
                        self.shared.fail(format!("评论加载失败：{message}"));
                    }
                }
            }
            Job::OpenCurrentArtists => {
                let artists = self.shared.read(|s| {
                    s.current.as_ref().map(|song| {
                        resolve_artists(&song.artist_list, song.artist_id, &song.artists)
                    })
                });
                if let Some(artists) = artists {
                    self.open_artists(artists);
                }
            }
            Job::OpenDetailArtists => {
                let artists = self.shared.read(|s| {
                    s.details.as_ref().map(|details| {
                        resolve_artists(&details.artists, details.artist_id, &details.artist)
                    })
                });
                if let Some(artists) = artists {
                    self.open_artists(artists);
                }
            }
            Job::PickArtist(id) => {
                self.shared.update(|s| s.artist_picker_open = false);
                if id > 0 {
                    self.handle(Job::OpenArtist(id));
                }
            }
            Job::CloseArtistPicker => self.shared.update(|s| s.artist_picker_open = false),
            Job::OpenUser(id) => {
                if id <= 0 {
                    return;
                }
                self.ensure_online();
                self.cancel_open_for_leave();
                self.push(Detail::User, id);
                self.load_user(id);
            }
            Job::Back => {
                if self.details.pop() {
                    if !self.details.overlay_active
                        && !self.on_library_page
                        && self.details.base.is_empty()
                        && let Some(id) = self.configured_default_playlist()
                    {
                        self.open_default_library(id);
                    } else {
                        self.sync_details();
                    }
                }
            }
            Job::SetDetailOverlay(active) => {
                if self.details.set_overlay(active) {
                    if !active
                        && !self.on_library_page
                        && self.details.base.is_empty()
                        && let Some(id) = self.configured_default_playlist()
                    {
                        self.open_default_library(id);
                    } else {
                        self.sync_details();
                    }
                }
            }
            Job::Close => {
                self.cancel_open();
                self.open_incomplete = None;
                self.default_library_bg_failed = None;
                self.base_is_default_library = false;
                self.clear_opened_locate_state();
                self.reset_album_extras();
                self.details.clear();
                let overlay_active = self.details.overlay_active;
                self.shared.update(|s| {
                    s.detail = Detail::Page;
                    s.overlay_detail = Detail::Page;
                    s.detail_overlay = overlay_active;
                    s.detail_default_library = false;
                    s.opened = None;
                    s.opened_songs.clear();
                    s.opened_songs.shrink_to_fit();
                    s.opened_scroll_key.clear();
                    s.opened_loading = false;
                    s.opened_more = false;
                    s.opened_loaded = 0;
                    s.opened_total = 0;
                    s.opened_has_current = false;
                    s.opened_locating = false;
                    s.album = None;
                    s.album_scroll_key.clear();
                    s.artist = None;
                    s.artist_scroll_key.clear();
                    s.user = None;
                    s.user_scroll_key.clear();
                    s.user_loading = false;
                    s.user_error.clear();
                });
            }
            Job::LocateCurrentInPlaylist => self.locate_current_in_playlist(true),
            Job::Play(source, index) => self.play_from(source, index),
            Job::PlayQueued(index) => {
                if index < self.queue.len() {
                    self.failures = 0;
                    self.start(index);
                }
            }
            // Roaming switches between continuing song by song and repeating the current track.
            Job::NextMode if self.in_fm() => {
                let mode = self.shared.read(|s| match s.mode {
                    PlayMode::RepeatOne => PlayMode::RepeatAll,
                    _ => PlayMode::RepeatOne,
                });
                self.set_mode(mode);
            }
            Job::NextMode => {
                let heart = self.can_heart();
                let mode = self.shared.read(|s| match s.mode {
                    PlayMode::RepeatAll => PlayMode::RepeatOne,
                    PlayMode::RepeatOne => PlayMode::Shuffle,
                    PlayMode::Shuffle if heart => PlayMode::Heart,
                    PlayMode::Shuffle | PlayMode::Heart => PlayMode::RepeatAll,
                });
                self.set_mode(mode);
            }
            Job::SetHeartMode(on) => {
                self.shared.update(|s| {
                    s.heart_mode = on;
                    save_settings(s);
                });
                if on {
                    self.ensure_playlists();
                } else if self.in_heart_mode() {
                    self.set_mode(PlayMode::RepeatAll);
                }
            }
            Job::HeartSongs(songs) => self.heart_songs(songs),
            Job::PlayFm => {
                self.ensure_online();
                self.start_fm();
            }
            Job::FmSongs(songs) => self.fm_songs(songs),
            Job::FmDislike => self.fm_dislike(),
            Job::DislikeCurrent => self.dislike_current(),
            Job::SetFmOnStart(on) => self.shared.update(|s| {
                s.fm_on_start = on;
                save_settings(s);
            }),
            Job::SetHotSearch(on) => self.shared.update(|s| {
                s.hot_search = on;
                save_settings(s);
            }),
            Job::SetFurigana(shown) => {
                self.shared.update(|s| {
                    s.show_furigana = shown;
                    save_settings(s);
                });
                self.show_desktop_lyrics();
            }
            Job::SetWordLyrics(on) => {
                self.shared.update(|s| {
                    s.word_lyrics = on;
                    save_settings(s);
                });
                self.shared.live(|live| live.lit = -1.0);
                // The song's own lines as the setting has them now.
                if let Some(song) = self.queue.get(self.at).filter(|song| song.file.is_empty()).cloned() {
                    self.lines.clear();
                    self.tell_lyrics();
                    self.lyrics_of(song.id);
                }
            }
            Job::SetUsbExclusive(on) => {
                self.audio.exclusive(on);
                self.shared.update(|s| {
                    s.usb_exclusive = on;
                    save_settings(s);
                });
            }
            Job::SetTogether(on) => {
                self.shared.update(|s| {
                    s.together = on;
                    save_settings(s);
                });
                if on {
                    self.find_room();
                } else {
                    self.leave_room();
                }
            }
            Job::SetTogetherOpen(open) => {
                if open {
                    self.ensure_online();
                }
                self.shared.update(|s| s.together_open = open);
            }
            Job::CreateTogether => {
                self.ensure_online();
                self.enter_room(None);
            }
            Job::JoinTogether(link) => {
                self.ensure_online();
                match together::invitation(&link) {
                    Ok(invitation) => self.enter_room(Some(invitation)),
                    Err(message) => self.shared.fail(message),
                }
            }
            Job::LeaveTogether => self.leave_room(),
            Job::CopyTogetherLink => {
                let link = self.shared.read(|s| s.together_link.clone());
                match bern::platform::copy_text(&link) {
                    Ok(()) => self.shared.tell("已复制邀请链接"),
                    Err(_) => self.shared.fail("无法复制邀请链接"),
                }
            }
            Job::TogetherEntered { info, inviter, fresh } => self.room_entered(&info, inviter, fresh),
            Job::TogetherNotEntered(message) => {
                self.shared.update(|s| s.together_busy = false);
                if let Some(message) = message {
                    self.shared.fail(message);
                }
            }
            Job::TogetherRead(answer) => self.room_read(answer),
            Job::TogetherMembers(info) => self.room_members(info),
            Job::TogetherHeartbeat(data) => {
                if let Some(room) = &mut self.room {
                    room.heartbeat_answered(&data);
                }
            }
            Job::TogetherList { songs, command, received } => {
                if self.room.is_some() {
                    let at = command.as_ref().and_then(|command| songs.iter().position(|song| song.id == command.playback.song)).unwrap_or(0);
                    self.following = true;
                    self.queue_list = 0;
                    self.set_queue(songs, at);
                    self.following = false;
                    if let Some(command) = command {
                        self.follow_room(command, received);
                    }
                }
            }
            Job::TogetherSong { song, command, received } => {
                if let (Some(song), true) = (song, self.room.is_some()) {
                    self.following = true;
                    self.queue.push(song);
                    self.publish_queue();
                    self.following = false;
                    self.follow_room(command, received);
                }
            }
            Job::Toggle => self.toggle(),
            Job::Next => self.advance(true, false),
            Job::Previous => {
                if self.position > 3.0 || self.queue.len() < 2 {
                    if self.left_at.is_some() {
                        return self.show_left(0.0, true);
                    }
                    self.audio.seek(0.0);
                    self.show_now_playing(Some(0.0));
                    self.moved_to(0.0);
                    if self.paused {
                        self.resume.place(self.at, 0.0);
                    }
                } else {
                    self.advance(false, false);
                }
            }
            Job::ShowPanel(panel) => {
                if !self.shared.read(|s| panel_allowed(s, &panel)) {
                    return;
                }
                self.shared.update(|s| s.panel = if s.panel == panel { Panel::Lyrics } else { panel });
                self.ensure_left_lyrics();
                self.load_panel();
            }
            Job::TogglePanel(panel) => {
                if !self.shared.read(|s| panel_allowed(s, &panel)) {
                    return;
                }
                self.shared.update(|s| {
                    if s.panel_open && s.panel == panel {
                        s.panel_open = false;
                    } else {
                        s.panel = panel;
                        s.panel_open = true;
                    }
                });
                self.ensure_left_lyrics();
                self.load_panel();
            }
            Job::SetCommentsEnabled(on) => self.set_panel_feature(Panel::Comments, on),
            Job::SetDetailsEnabled(on) => self.set_panel_feature(Panel::Details, on),
            Job::MoreComments => {
                let song = self.shared.read(|s| {
                    (panel_allowed(s, &Panel::Comments) && !s.comments_loading && s.comments_more)
                        .then_some(s.current_id)
                });
                if let Some(song) = song.filter(|song| *song > 0 && *song == self.comments_for) {
                    self.load_comments(song, self.comments_page + 1);
                }
            }
            Job::CommentsLoaded { song, generation, page, result } => {
                if !self.shared.read(|s| panel_response_current(s, &Panel::Comments, song, generation, self.comments_generation))
                {
                    return;
                }
                match result {
                    Ok(data) => {
                        self.comments_page = page;
                        self.shared.update(|s| {
                            let more: Vec<_> = data["comments"].as_array()
                                .map(|all| all.iter().map(convert::comment).collect()).unwrap_or_default();
                            if page == 1 { s.comments = more; } else { s.comments.extend(more); }
                            s.comments_total = data["totalCount"].as_i64().unwrap_or(s.comments.len() as i64);
                            s.comments_more = data["hasMore"].as_bool().unwrap_or(false);
                            s.comments_loading = false;
                        });
                    }
                    Err(message) => {
                        if page == 1 { self.comments_for = 0; }
                        self.shared.update(|s| s.comments_loading = false);
                        self.shared.fail(format!("评论加载失败：{message}"));
                    }
                }
            }
            Job::DetailsLoaded {
                song,
                generation,
                album,
                artist,
                album_id,
                artist_id,
                song_artists,
                song_artists_text,
            } => {
                self.shared.update(|s| {
                    if panel_response_current(s, &Panel::Details, song, generation, self.details_generation) {
                        let mut details = convert::details(&album, &artist);
                        if details.album_id <= 0 {
                            details.album_id = album_id;
                        }
                        let resolved = resolve_artists(
                            &song_artists,
                            if details.artist_id > 0 { details.artist_id } else { artist_id },
                            if !song_artists_text.is_empty() {
                                &song_artists_text
                            } else {
                                &details.artist
                            },
                        );
                        if !song_artists_text.is_empty() {
                            details.artist = song_artists_text;
                        }
                        if let Some(first) = resolved.first() {
                            details.artist_id = first.id;
                        } else if details.artist_id <= 0 {
                            details.artist_id = artist_id;
                        }
                        details.artists = resolved;
                        s.details = Some(details);
                        s.details_loading = false;
                    }
                });
            }
            Job::SetOrder(order) => {
                self.last_playlist_locate = None;
                self.shared.update(|s| {
                    arrange(&mut s.opened_songs, &order, s.order_reversed);
                    arrange(&mut s.local, &order, s.order_reversed);
                    s.order = order;
                    save_settings(s);
                });
                self.fulfill_pending_playlist_locate();
            }
            Job::SetOrderReversed(reversed) => {
                self.last_playlist_locate = None;
                self.shared.update(|s| {
                    arrange(&mut s.opened_songs, &s.order, reversed);
                    arrange(&mut s.local, &s.order, reversed);
                    s.order_reversed = reversed;
                    save_settings(s);
                });
                self.fulfill_pending_playlist_locate();
            }
            Job::SetShowPlays(shown) => self.shared.update(|s| {
                s.show_plays = shown;
                save_settings(s);
            }),
            Job::SetDefaultPlaylist(id) => {
                let on_library = self.on_library_page;
                let single_matching_base = !self.details.overlay_active
                    && self.details.base.len() == 1
                    && self.details.base.first() == Some(&(Detail::Playlist, id));
                let was_bg_default =
                    self.base_is_default_library && !on_library && !self.details.overlay_active;
                let local_exists = crate::playlists::is_local(id) && self.local_playlists.exists(id);
                self.default_library_bg_failed = None;
                self.shared.update(|s| {
                    s.default_playlist = id;
                    s.opened_is_default =
                        id != 0 && s.opened.as_ref().is_some_and(|list| list.id == id);
                    let valid_default = local_exists || (id > 0 && s.netease && s.login == Login::In);
                    if valid_default && on_library && single_matching_base {
                        s.detail_default_library = true;
                    } else if !s.opened_is_default || id == 0 {
                        s.detail_default_library = false;
                    }
                    save_settings(s);
                });
                let configured = self.configured_default_playlist();
                if id != 0 && on_library && single_matching_base && configured == Some(id) {
                    self.base_is_default_library = true;
                } else if id == 0 || !single_matching_base {
                    self.base_is_default_library = false;
                    if was_bg_default {
                        if let Some(next_id) = configured {
                            self.open_default_library(next_id);
                        } else {
                            self.handle(Job::Close);
                        }
                    } else if configured.is_some()
                        && !on_library
                        && !self.details.overlay_active
                        && self.details.base.is_empty()
                    {
                        self.ensure_background_default_library();
                    }
                }
            }
            Job::PageChanged(library) => {
                self.on_library_page = library;
                if library {
                    self.ensure_playlists();
                }
                let default_id = self.configured_default_playlist();
                let keep_default_library = default_id.is_some_and(|id| {
                    self.base_matches_default_library(id)
                        && self.shared.read(|s| {
                            s.detail_default_library
                                && s.detail == Detail::Playlist
                                && s.opened.as_ref().is_some_and(|list| list.id == id)
                        })
                });
                if keep_default_library {
                    if !self.details.overlay.is_empty() {
                        self.details.overlay.clear();
                        self.sync_details();
                    }
                    self.shared.update(|s| {
                        s.library_page_active = library;
                    });
                    if library
                        && let Some(id) = default_id
                        && self.default_library_bg_failed == Some(id)
                        && self.open_task.is_none()
                    {
                        self.open_default_library(id);
                    }
                    return;
                }
                if let Some(id) = default_id {
                    let promote_in_place = self.details.overlay.is_empty()
                        && self.details.base.len() == 1
                        && self.details.base.first() == Some(&(Detail::Playlist, id))
                        && self.shared.read(|s| {
                            s.detail == Detail::Playlist
                                && s.opened.as_ref().is_some_and(|list| list.id == id)
                        });
                    if promote_in_place {
                        self.base_is_default_library = true;
                        self.default_library_bg_failed = None;
                        self.shared.update(|s| {
                            s.detail_default_library = true;
                            s.opened_is_default = true;
                            s.library_page_active = library;
                        });
                        if self.open_incomplete == Some(id) && self.open_task.is_none() {
                            self.open_playlist(id, None, true);
                        }
                        return;
                    }
                    if !self.details.overlay.is_empty() {
                        self.details.overlay.clear();
                    }
                    self.open_default_library(id);
                    return;
                }
                let has_detail = self.open_task.is_some()
                    || self.open_incomplete.is_some()
                    || self.pending_playlist_locate.is_some()
                    || !self.details.base.is_empty()
                    || !self.details.overlay.is_empty()
                    || self.shared.read(|s| {
                        s.detail != Detail::Page
                            || s.overlay_detail != Detail::Page
                            || s.opened.is_some()
                            || s.album.is_some()
                            || s.artist.is_some()
                            || s.user.is_some()
                    });
                if has_detail {
                    self.handle(Job::Close);
                }
                self.shared.update(|s| {
                    s.library_page_active = library;
                });
            }
            Job::SetQuality(quality) => {
                let vivid_notice = matches!(quality, Quality::Vivid) && !audio::av3a::is_ready();
                self.shared.update(|s| {
                    s.quality = quality;
                    save_settings(s);
                });
                if vivid_notice {
                    self.shared.tell(audio::av3a::unavailable_reason());
                }
            }
            Job::SetTranslation(shown) => self.shared.update(|s| {
                s.show_translation = shown;
                save_settings(s);
            }),
            Job::SetLyricSize(size) => self.shared.update(|s| {
                s.lyric_metrics = lyric_metrics(&size);
                s.lyric_size = size;
                save_settings(s);
            }),
            Job::StepLyricSize(larger) => self.shared.update(|s| {
                let next = step_lyric_size(&s.lyric_size, larger);
                if next != s.lyric_size {
                    s.lyric_metrics = lyric_metrics(&next);
                    s.lyric_size = next;
                    save_settings(s);
                }
            }),
            Job::SetLyricAlign(align) => self.shared.update(|s| {
                s.lyric_align = align;
                save_settings(s);
            }),
            Job::SetBackdrop(shown) => self.shared.update(|s| {
                s.backdrop = shown;
                save_settings(s);
            }),
            Job::SetCoverGlow(shown) => self.shared.update(|s| {
                s.cover_glow = shown;
                save_settings(s);
            }),
            Job::SetLowPower(enabled) => self.shared.update(|s| {
                s.low_power = if enabled {
                    LowPowerMode::On
                } else {
                    LowPowerMode::Off
                };
                save_settings(s);
            }),
            Job::SetShowFormat(shown) => self.shared.update(|s| {
                s.show_format = shown;
                save_settings(s);
            }),
            Job::SetCoverLyrics(shown) => self.shared.update(|s| {
                s.cover_lyrics = shown;
                save_settings(s);
            }),
            Job::SetDesktopLyrics(shown) => {
                // Android asks the user first; the lyrics show once allowed.
                if shown && !bern::overlay::allowed() {
                    bern::overlay::ask();
                }
                if !shown {
                    self.flush_desktop_style();
                    bern::window::close(desktop_style::SETTINGS_WINDOW_ID);
                }
                self.shared.update(|s| {
                    s.desktop_lyrics = shown;
                    save_settings(s);
                });
                if shown {
                    self.ensure_left_lyrics();
                }
                self.desktop_lyrics();
            }
            Job::SetDesktopLyricsLocked(locked) => {
                if locked {
                    self.flush_desktop_style();
                    bern::window::close(desktop_style::SETTINGS_WINDOW_ID);
                }
                self.shared.update(|s| {
                    s.desktop_lyrics_locked = locked;
                    save_settings(s);
                });
                self.desktop_lyrics();
            }
            Job::EditDesktopStyle(edit) => self.edit_desktop_style(edit),
            Job::EnterMiniWindow => self.enter_mini_window(),
            Job::SetMiniWindow(shown) => self.set_mini_window(shown),
            Job::ToggleMiniWindow => self.toggle_mini_window(),
            Job::RestoreFromMini => self.restore_from_mini(),
            Job::CloseMiniWindow => self.close_mini_window(),
            Job::ToggleMiniVolume => self.shared.update(|s| {
                s.mini_volume_open = !s.mini_volume_open;
            }),
            Job::ToggleMiniPlaylist => {
                let mut opened = false;
                self.shared.update(|s| {
                    s.mini_playlist_open = !s.mini_playlist_open;
                    opened = s.mini_playlist_open;
                    if s.mini_playlist_open {
                        s.mini_playlist_scroll_tick += 1;
                    }
                });
                if opened {
                    self.prefetch_queue_covers();
                }
            }
            Job::SetMiniWindowBlur(on) => self.shared.update(|s| {
                s.mini_window_blur = on;
                save_settings(s);
            }),
            Job::SetMiniWindowSnap(on) => self.shared.update(|s| {
                s.mini_window_snap = on;
                save_settings(s);
            }),
            Job::SetMiniWindowTheme(theme) => self.shared.update(|s| {
                s.mini_window_theme = theme;
                save_settings(s);
            }),
            Job::SetMiniWindowLyricEffect(effect) => self.shared.update(|s| {
                s.mini_window_lyric_effect = effect;
                save_settings(s);
            }),
            Job::SetUiFont(family) => {
                self.ensure_system_fonts();
                let family = family.trim().to_string();
                let system_fonts = self.system_fonts.clone();
                self.shared.update(|s| {
                    s.ui_font = family;
                    s.font_options = fonts::build_options(
                        &s.custom_fonts,
                        &system_fonts,
                        &[&s.ui_font, &s.lyric_font, &s.track_font],
                    );
                    save_settings(s);
                });
                self.show_desktop_lyrics();
            }
            Job::SetLyricFont(family) => {
                self.ensure_system_fonts();
                let family = family.trim().to_string();
                let system_fonts = self.system_fonts.clone();
                self.shared.update(|s| {
                    s.lyric_font = family;
                    s.font_options = fonts::build_options(
                        &s.custom_fonts,
                        &system_fonts,
                        &[&s.ui_font, &s.lyric_font, &s.track_font],
                    );
                    save_settings(s);
                });
                self.show_desktop_lyrics();
            }
            Job::SetTrackFont(family) => {
                self.ensure_system_fonts();
                let family = family.trim().to_string();
                let system_fonts = self.system_fonts.clone();
                self.shared.update(|s| {
                    s.track_font = family;
                    s.font_options = fonts::build_options(
                        &s.custom_fonts,
                        &system_fonts,
                        &[&s.ui_font, &s.lyric_font, &s.track_font],
                    );
                    save_settings(s);
                });
            }
            Job::ImportFont(url) => {
                self.ensure_system_fonts();
                let jobs = self.jobs.clone();
                let existing_custom = self.shared.read(|s| s.custom_fonts.clone());
                tokio::task::spawn_blocking(move || {
                    let result = fonts::import_font_file(&url, &existing_custom);
                    let _ = jobs.send(Job::FontImported(result));
                });
            }
            Job::FontImported(result) => match result {
                Ok(imported) => {
                    let imported_label = imported.family.clone();
                    let imported_key = imported.family.to_lowercase();
                    let system_fonts = self.system_fonts.clone();
                    let mut obsolete_files = Vec::new();
                    self.shared.update(|s| {
                        s.custom_fonts.retain(|existing| {
                            let duplicate = existing.file == imported.file
                                || existing.family.to_lowercase() == imported_key;
                            if duplicate && existing.file != imported.file {
                                obsolete_files.push(existing.file.clone());
                            }
                            !duplicate
                        });
                        s.custom_fonts.push(imported);
                        s.has_custom_fonts = !s.custom_fonts.is_empty();
                        s.font_options = fonts::build_options(
                            &s.custom_fonts,
                            &system_fonts,
                            &[&s.ui_font, &s.lyric_font, &s.track_font],
                        );
                        save_settings(s);
                    });
                    for old in obsolete_files {
                        fonts::delete_font_file(&old);
                    }
                    self.shared.tell(format!("已导入字体「{imported_label}」"));
                }
                Err(message) => self.shared.fail(message),
            },
            Job::RemoveCustomFont(file) => {
                self.ensure_system_fonts_sync();
                let system_fonts = self.system_fonts.clone();
                let mut overlay_changed = false;
                let mut removed_file: Option<String> = None;
                self.shared.update(|s| {
                    let Some(pos) = s.custom_fonts.iter().position(|f| f.file == file) else {
                        return;
                    };
                    let removed = s.custom_fonts.remove(pos);
                    removed_file = Some(removed.file);
                    let removed_families = if removed.families.is_empty() {
                        vec![removed.family]
                    } else {
                        removed.families
                    };
                    overlay_changed = fonts::reset_removed_slots(
                        &mut s.ui_font,
                        &mut s.lyric_font,
                        &mut s.track_font,
                        &removed_families,
                        &s.custom_fonts,
                        &system_fonts,
                    );
                    s.has_custom_fonts = !s.custom_fonts.is_empty();
                    s.font_options = fonts::build_options(
                        &s.custom_fonts,
                        &system_fonts,
                        &[&s.ui_font, &s.lyric_font, &s.track_font],
                    );
                    save_settings(s);
                });
                if let Some(file) = removed_file {
                    fonts::delete_font_file(&file);
                }
                if overlay_changed {
                    self.show_desktop_lyrics();
                }
            }
            Job::SetBernCredit(on) => self.shared.update(|s| {
                s.bern_credit = on;
                save_settings(s);
            }),
            Job::OpenBernHomepage => {
                if self.shared.read(|s| s.bern_credit && s.bern_link_supported)
                    && let Err(error) = bern::platform::open_https(BERN_HOMEPAGE)
                {
                    let supported = bern::platform::can_open_https(BERN_HOMEPAGE);
                    self.shared.update(|s| s.bern_link_supported = supported);
                    self.shared.fail(error.message);
                }
            }
            Job::SetAutoCheckUpdates(enabled) => self.shared.update(|s| {
                s.auto_check_updates = enabled;
                save_settings(s);
            }),
            Job::CheckUpdate => {
                if self.shared.read(|s| s.update_checking) {
                    return;
                }
                self.shared.update(|s| s.update_checking = true);
                let (http, jobs) = (self.http().clone(), self.jobs.clone());
                tokio::spawn(async move {
                    let result = update::fetch_latest(&http, env!("CARGO_PKG_VERSION")).await;
                    let _ = jobs.send(Job::UpdateChecked {
                        silent: false,
                        result,
                    });
                });
            }
            Job::UpdateChecked { silent, result } => match result {
                Ok(release) => {
                    if update::is_newer(&release.version, env!("CARGO_PKG_VERSION")) {
                        let version_changed = self
                            .update_release
                            .as_ref()
                            .is_none_or(|prev| prev.version != release.version);
                        if version_changed {
                            if let Some(cancel) = self.update_download_cancel.take() {
                                cancel.store(true, Ordering::Relaxed);
                                self.update_download_gen = self.update_download_gen.wrapping_add(1);
                            }
                            self.update_downloaded_path = None;
                        }
                        let is_english = bern::platform::ui_language()
                            .to_ascii_lowercase()
                            .starts_with("en");
                        let asset = release.asset.as_ref();
                        let can_download =
                            asset.is_some_and(|a| a.install_mode.supports_in_app_download());
                        let asset_name = asset.map(|a| a.name.clone()).unwrap_or_default();
                        let asset_size = asset.map(|a| a.size as i64).unwrap_or(0);
                        let download_label = asset
                            .map(|a| a.install_mode.download_label(is_english))
                            .unwrap_or(if is_english {
                                "Download Update"
                            } else {
                                "下载更新"
                            })
                            .to_string();
                        let action_label = asset
                            .map(|a| a.install_mode.action_label(is_english))
                            .unwrap_or(if is_english {
                                "Install Update"
                            } else {
                                "立即安装"
                            })
                            .to_string();
                        self.update_release = Some(release.clone());
                        self.shared.update(|s| {
                            s.update_checking = false;
                            s.update_available = true;
                            s.update_badge = 1;
                            s.update_version = release.version;
                            s.update_notes = release.notes;
                            s.update_url = release.url;
                            s.update_can_download = can_download;
                            s.update_asset_name = asset_name;
                            s.update_asset_size = asset_size;
                            s.update_download_label = download_label;
                            s.update_action_label = action_label;
                            if version_changed {
                                s.update_stage.clear();
                                s.update_progress = 0.0;
                                s.update_downloaded_bytes = 0;
                                s.update_progress_text.clear();
                                s.update_status_text.clear();
                                s.update_saved_path.clear();
                            }
                            if !silent {
                                s.update_modal_open = true;
                            }
                        });
                    } else {
                        self.update_release = None;
                        self.shared.update(|s| {
                            s.update_checking = false;
                            s.update_available = false;
                            s.update_badge = 0;
                        });
                        if !silent {
                            self.shared.tell("已是最新版本");
                        }
                    }
                }
                Err(message) => {
                    self.shared.update(|s| s.update_checking = false);
                    if !silent {
                        self.shared.fail(message);
                    }
                }
            },
            Job::OpenUpdateModal => {
                if self.shared.read(|s| s.update_available) {
                    self.shared.update(|s| s.update_modal_open = true);
                } else {
                    let _ = self.jobs.send(Job::CheckUpdate);
                }
            }
            Job::DismissUpdateModal => {
                self.shared.update(|s| s.update_modal_open = false);
            }
            Job::StartUpdateDownload => {
                let busy = self.shared.read(|s| {
                    matches!(
                        s.update_stage.as_str(),
                        "downloading" | "verifying" | "installing"
                    )
                });
                if busy {
                    return;
                }
                let Some(asset) = self
                    .update_release
                    .as_ref()
                    .and_then(|r| r.asset.clone())
                    .filter(|a| a.install_mode.supports_in_app_download())
                else {
                    return;
                };
                if let Some(prev) = self.update_download_cancel.take() {
                    prev.store(true, Ordering::Relaxed);
                }
                self.update_download_gen = self.update_download_gen.wrapping_add(1);
                let generation = self.update_download_gen;
                let cancel = Arc::new(AtomicBool::new(false));
                self.update_download_cancel = Some(cancel.clone());
                let total_size = asset.size;

                self.shared.update(|s| {
                    s.update_stage = "downloading".to_string();
                    s.update_progress = 0.0;
                    s.update_downloaded_bytes = 0;
                    s.update_progress_text = update::format_progress(0, total_size);
                    s.update_status_text.clear();
                });

                let http = self.http().clone();
                let jobs = self.jobs.clone();
                let jobs_progress = self.jobs.clone();
                tokio::spawn(async move {
                    let result = update::download_asset(
                        &http,
                        env!("CARGO_PKG_VERSION"),
                        &asset,
                        cancel,
                        move |event| match event {
                            update::DownloadEvent::Progress { downloaded, total } => {
                                let _ = jobs_progress.send(Job::UpdateDownloadProgress {
                                    generation,
                                    downloaded,
                                    total,
                                });
                            }
                            update::DownloadEvent::Verifying => {
                                let _ = jobs_progress
                                    .send(Job::UpdateDownloadVerifying { generation });
                            }
                        },
                    )
                    .await;
                    let _ = jobs.send(Job::UpdateDownloadFinished { generation, result });
                });
            }
            Job::CancelUpdateDownload => {
                if let Some(cancel) = self.update_download_cancel.take() {
                    cancel.store(true, Ordering::Relaxed);
                }
                self.update_download_gen = self.update_download_gen.wrapping_add(1);
                self.shared.update(|s| {
                    if matches!(s.update_stage.as_str(), "downloading" | "verifying") {
                        s.update_stage.clear();
                        s.update_progress = 0.0;
                        s.update_downloaded_bytes = 0;
                        s.update_progress_text.clear();
                        s.update_status_text.clear();
                    }
                });
            }
            Job::UpdateDownloadProgress {
                generation,
                downloaded,
                total,
            } => {
                if generation != self.update_download_gen {
                    return;
                }
                let ratio = if total > 0 {
                    (downloaded as f64 / total as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let text = update::format_progress(downloaded, total);
                self.shared.update(|s| {
                    s.update_progress = ratio;
                    s.update_downloaded_bytes = downloaded as i64;
                    s.update_progress_text = text;
                });
            }
            Job::UpdateDownloadVerifying { generation } => {
                if generation != self.update_download_gen {
                    return;
                }
                self.shared.update(|s| {
                    s.update_stage = "verifying".to_string();
                    s.update_progress = 1.0;
                });
            }
            Job::UpdateDownloadFinished { generation, result } => {
                if generation != self.update_download_gen {
                    return;
                }
                self.update_download_cancel = None;
                match result {
                    Ok(path) => {
                        let mode = self
                            .update_release
                            .as_ref()
                            .and_then(|r| r.asset.as_ref())
                            .map(|a| a.install_mode)
                            .unwrap_or(update::InstallMode::OpenReleasePage);
                        let is_english = bern::platform::ui_language()
                            .to_ascii_lowercase()
                            .starts_with("en");
                        let saved_str = path.to_string_lossy().to_string();
                        self.update_downloaded_path = Some(path);
                        self.shared.update(|s| {
                            s.update_progress = 1.0;
                            s.update_saved_path = saved_str;
                            if mode == update::InstallMode::IosIpaToFiles {
                                s.update_stage = "saved".to_string();
                                s.update_status_text = if is_english {
                                    "Saved to Files › Enji Music › Updates".to_string()
                                } else {
                                    "已保存到「文件」› Enji Music › Updates".to_string()
                                };
                            } else {
                                s.update_stage = "ready".to_string();
                                s.update_status_text.clear();
                            }
                        });
                    }
                    Err(err) => {
                        self.shared.update(|s| {
                            s.update_stage = "error".to_string();
                            s.update_status_text = err;
                        });
                    }
                }
            }
            Job::ApplyDownloadedUpdate => {
                if self.shared.read(|s| s.update_stage == "installing") {
                    return;
                }
                let Some(path) = self.update_downloaded_path.clone() else {
                    return;
                };
                let Some(mode) = self
                    .update_release
                    .as_ref()
                    .and_then(|r| r.asset.as_ref())
                    .map(|a| a.install_mode)
                else {
                    return;
                };
                self.shared.update(|s| {
                    s.update_stage = "installing".to_string();
                    s.update_status_text.clear();
                });
                let jobs = self.jobs.clone();
                tokio::spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        update::installer::apply_update(mode, &path)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("启动安装失败：{e}")));
                    let _ = jobs.send(Job::UpdateApplied(result));
                });
            }
            Job::UpdateApplied(result) => {
                let is_ios_saved = self
                    .update_release
                    .as_ref()
                    .and_then(|r| r.asset.as_ref())
                    .is_some_and(|a| a.install_mode == update::InstallMode::IosIpaToFiles);
                match result {
                    Ok(update::installer::ApplyOutcome::ExitNow) => {
                        // Give the detached updater script a moment to start cleanly,
                        // then exit so it can swap files and relaunch Enji.
                        tokio::spawn(async {
                            tokio::time::sleep(Duration::from_millis(150)).await;
                            std::process::exit(0);
                        });
                    }
                    Ok(update::installer::ApplyOutcome::OpenedExternal) => {
                        let is_english = bern::platform::ui_language()
                            .to_ascii_lowercase()
                            .starts_with("en");
                        self.shared.update(|s| {
                            s.update_stage = if is_ios_saved {
                                "saved".to_string()
                            } else {
                                "ready".to_string()
                            };
                            if is_ios_saved {
                                s.update_status_text = if is_english {
                                    "Saved to Files › Enji Music › Updates".to_string()
                                } else {
                                    "已保存到「文件」› Enji Music › Updates".to_string()
                                };
                            }
                        });
                    }
                    Err(err) => {
                        self.shared.update(|s| {
                            s.update_stage = if is_ios_saved {
                                "saved".to_string()
                            } else {
                                "ready".to_string()
                            };
                            s.update_status_text = err;
                        });
                    }
                }
            }
            Job::OpenUpdateRelease => {
                let url = self.shared.read(|s| {
                    if s.update_url.starts_with("https://") {
                        s.update_url.clone()
                    } else {
                        update::GITHUB_RELEASES_LATEST_URL.to_string()
                    }
                });
                self.shared.update(|s| s.update_modal_open = false);
                if self.shared.read(|s| s.github_link_supported)
                    && let Err(error) = bern::platform::open_https(&url)
                {
                    let supported = bern::platform::can_open_https(&url);
                    self.shared.update(|s| s.github_link_supported = supported);
                    self.shared.fail(error.message);
                }
            }
            Job::OpenGithubRepo => {
                if self.shared.read(|s| s.github_link_supported)
                    && let Err(error) = bern::platform::open_https(update::GITHUB_REPO_URL)
                {
                    let supported = bern::platform::can_open_https(update::GITHUB_REPO_URL);
                    self.shared.update(|s| s.github_link_supported = supported);
                    self.shared.fail(error.message);
                }
            }
            Job::CopyExternalAiPrompt => {
                let is_english = bern::platform::ui_language()
                    .trim()
                    .to_ascii_lowercase()
                    .starts_with("en");
                match bern::external_ai::copy_prompt() {
                    Ok(_) => self.shared.tell(if is_english {
                        "External AI prompt copied"
                    } else {
                        "已复制外部 AI 提示词"
                    }),
                    Err(error) => {
                        if error.code == "skill_unavailable" {
                            self.shared.update_scalars(|s| s.external_ai_available = false);
                            self.shared.fail(if is_english {
                                "External AI skill file is not available in this build"
                            } else {
                                "当前构建未包含外部 AI 技能文件"
                            });
                        } else {
                            self.shared.fail(error.message);
                        }
                    }
                }
            }
            Job::SetRealIpEnabled(enabled) => {
                let custom_ip = self.shared.read(|s| s.real_ip.clone());
                self.shared.update(|s| {
                    s.real_ip_enabled = enabled;
                    save_settings(s);
                });
                enji_kit::set_real_ip(enabled, &custom_ip);
            }
            Job::SetRealIp(raw) => match enji_kit::parse_real_ip(&raw) {
                Ok(normalized) => {
                    let enabled = self.shared.read(|s| s.real_ip_enabled);
                    self.shared.update(|s| {
                        s.real_ip = normalized.clone();
                        save_settings(s);
                    });
                    enji_kit::set_real_ip(enabled, &normalized);
                    if normalized.is_empty() {
                        self.shared.tell("已清除自定义国内 IP，将自动随机");
                    } else {
                        self.shared.tell(format!("已应用国内 IP：{normalized}"));
                    }
                }
                Err(message) => self.shared.fail(message),
            },
            Job::SetWebUiEnabled(enabled) => {
                self.shared.update(|s| {
                    s.web_ui_enabled = enabled;
                    save_settings(s);
                });
                let status = apply_web_ui(&self.shared);
                self.web_ui_observed = (bern::web_ui::available(), status.clone());
                if enabled && let bern::web_ui::Status::Failed(err) = status {
                    self.shared.fail(format!("网页控制启动失败：{err}"));
                }
            }
            Job::SetWebUiPort(raw) => match parse_web_ui_port(&raw) {
                Ok((_, normalized)) => {
                    let enabled = self.shared.read(|s| s.web_ui_enabled);
                    self.shared.update(|s| {
                        s.web_ui_port = normalized;
                        save_settings(s);
                    });
                    if enabled {
                        let status = apply_web_ui(&self.shared);
                        self.web_ui_observed = (bern::web_ui::available(), status.clone());
                        match status {
                            bern::web_ui::Status::Running { port } => {
                                self.shared.tell(format!("网页控制已在端口 {port} 启动"));
                            }
                            bern::web_ui::Status::Failed(err) => {
                                self.shared.fail(format!("网页控制启动失败：{err}"));
                            }
                            bern::web_ui::Status::Stopped => {}
                        }
                    } else {
                        self.shared.tell("端口已更新");
                    }
                }
                Err(message) => self.shared.fail(message),
            },
            Job::OpenWebUi => {
                let url = self.shared.read(|s| {
                    (s.web_ui_running && !s.web_ui_local_url.is_empty())
                        .then(|| s.web_ui_local_url.clone())
                });
                if let Some(url) = url
                    && let Err(error) = bern::platform::open_local_http(&url)
                {
                    let can_open = bern::platform::can_open_local_http(&url);
                    self.shared.update(|s| s.web_ui_can_open = can_open);
                    self.shared.fail(error.message);
                }
            }
            Job::CopyWebUiUrl(url) => {
                let url = url.trim();
                if !url.is_empty() {
                    match bern::platform::copy_text(url) {
                        Ok(()) => self.shared.tell("已复制地址"),
                        Err(_) => self.shared.fail("无法复制地址"),
                    }
                }
            }
            Job::CopyText(kind, text) => {
                let text = text.trim();
                if !text.is_empty() {
                    let (ok_msg, err_msg) = match kind {
                        CopyKind::SongName => ("已复制歌曲名", "无法复制歌曲名"),
                        CopyKind::ArtistName => ("已复制歌手名", "无法复制歌手名"),
                        CopyKind::LyricText => ("已复制歌词原文", "无法复制歌词原文"),
                        CopyKind::LyricTranslation => ("已复制歌词翻译", "无法复制歌词翻译"),
                        CopyKind::Comment => ("已复制评论", "无法复制评论"),
                    };
                    match bern::platform::copy_text(text) {
                        Ok(()) => self.shared.tell(ok_msg),
                        Err(_) => self.shared.fail(err_msg),
                    }
                }
            }
            Job::CopyRuntimeLogs { level, keyword, limit } => {
                let is_english = bern::platform::ui_language()
                    .trim()
                    .to_ascii_lowercase()
                    .starts_with("en");
                let query = crate::runtime_log_query(level, &keyword, limit);
                let text = bern::logs::export_text(&query);
                if text.is_empty() {
                    self.shared.tell(if is_english {
                        "No logs to copy"
                    } else {
                        "暂无可复制的日志"
                    });
                } else {
                    match bern::platform::copy_text(&text) {
                        Ok(()) => self.shared.tell(if is_english {
                            "Runtime logs copied"
                        } else {
                            "已复制运行日志"
                        }),
                        Err(_) => self.shared.fail(if is_english {
                            "Unable to copy runtime logs"
                        } else {
                            "无法复制运行日志"
                        }),
                    }
                }
            }
            Job::CopyRuntimeLogLine(line) => {
                let line = line.trim();
                if !line.is_empty() {
                    let is_english = bern::platform::ui_language()
                        .trim()
                        .to_ascii_lowercase()
                        .starts_with("en");
                    match bern::platform::copy_text(line) {
                        Ok(()) => self.shared.tell(if is_english {
                            "Log entry copied"
                        } else {
                            "已复制日志条目"
                        }),
                        Err(_) => self.shared.fail(if is_english {
                            "Unable to copy log entry"
                        } else {
                            "无法复制日志条目"
                        }),
                    }
                }
            }
            Job::ExportRuntimeLogs { target, level, keyword, limit } => {
                let target = target.trim();
                if !target.is_empty() {
                    let is_english = bern::platform::ui_language()
                        .trim()
                        .to_ascii_lowercase()
                        .starts_with("en");
                    let query = crate::runtime_log_query(level, &keyword, limit);
                    let text = bern::logs::export_text(&query);
                    match bern::files::write(target, text.as_bytes()) {
                        Ok(()) => self.shared.tell(if is_english {
                            "Runtime logs exported"
                        } else {
                            "已导出运行日志"
                        }),
                        Err(error) => self.shared.fail(if is_english {
                            format!("Failed to export runtime logs: {}", error.message)
                        } else {
                            format!("导出运行日志失败：{}", error.message)
                        }),
                    }
                }
            }
            Job::SetSpeakerLyrics(shown) => {
                self.shared.update(|s| {
                    s.speaker_lyrics = shown;
                    save_settings(s);
                });
                if shown {
                    self.ensure_left_lyrics();
                }
                self.speaker_lyrics();
            }
            Job::Download(source, index) => {
                self.ensure_source(&source);
                if let Some(song) = self.song_at(&source, index) {
                    self.download(song);
                }
            }
            Job::DownloadCurrent => {
                if let Some(song) = self.shared.read(|s| s.current.clone()) {
                    self.download(song);
                }
            }
            Job::DownloadProgress { id, progress } => self.shared.update(|s| {
                if let Some(download) = s.downloads.iter_mut().find(|download| download.id == id) {
                    download.progress = progress;
                }
                downloads_changed(s);
            }),
            Job::Downloaded { song, path } => {
                self.ensure_downloaded();
                self.ensure_library(false);
                let url = local::file_url(&path);
                self.downloaded.insert(url.clone(), downloads::Origin { id: song.id, album: song.album_id, artist: song.artist_id });
                // The library reads the downloads folder without auto-scan filtering.
                let covered = self.library.folders.iter().any(|folder| {
                    !folder.auto_scan && {
                        let folder = folder.url.trim_end_matches('/');
                        url.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
                    }
                });
                if !covered {
                    self.library.folders.push(local::Folder::new(local::file_url(&downloads::dir())));
                    self.library.save();
                    self.publish_library();
                }
                for queued in &mut self.queue {
                    downloaded_copy(queued, song.id, &url);
                }
                self.shared.update(|s| {
                    if let Some(current) = &mut s.current {
                        downloaded_copy(current, song.id, &url);
                    }
                    for list in [&mut s.queue, &mut s.opened_songs, &mut s.album_songs, &mut s.artist_songs, &mut s.user_top_songs, &mut s.top_songs] {
                        for listed in list {
                            downloaded_copy(listed, song.id, &url);
                        }
                    }
                    s.downloads.retain(|download| download.id != song.id);
                    downloads_changed(s);
                });
                self.shared.tell(format!("《{}》已下载", song.name));
                self.rescan();
            }
            Job::DownloadFailed { id, message } => {
                self.shared.update(|s| {
                    s.downloads.retain(|download| download.id != id);
                    downloads_changed(s);
                });
                self.shared.fail(message);
            }
            Job::SetAppearance(appearance) => self.shared.update(|s| {
                s.appearance = appearance;
                save_settings(s);
            }),
            Job::SetShortcut(action, value) => self.shared.update_scalars(|s| {
                if keys::apply_change(s, action, value) {
                    save_settings(s);
                }
            }),
            Job::ResetShortcut(action) => self.shared.update_scalars(|s| {
                if keys::reset_one(s, action) {
                    save_settings(s);
                }
            }),
            Job::ResetShortcuts => self.shared.update_scalars(|s| {
                keys::reset_all(s);
                save_settings(s);
            }),
            Job::SetGlobalShortcutsEnabled(enabled) => {
                let snapshot = self.shared.read(|s| s.clone());
                let changed = snapshot.global_shortcuts_enabled != enabled;
                if changed {
                    self.shared.update_scalars(|s| {
                        s.global_shortcuts_enabled = enabled;
                        save_settings(s);
                    });
                    let updated = self.shared.read(|s| s.clone());
                    let errors = keys::sync_os_global_shortcuts(&updated);
                    if enabled
                        && let Some(bern::global_shortcut::RegisterError::Taken { keys: taken, .. }) =
                            errors.into_iter().find(|e| {
                                matches!(e, bern::global_shortcut::RegisterError::Taken { .. })
                            })
                    {
                        self.shared.update_scalars(|s| {
                            keys::push_notice(
                                s,
                                ShortcutNotice::GlobalSystemTaken {
                                    keys: keys::display(&taken),
                                },
                            );
                        });
                    }
                }
            }
            Job::SetGlobalShortcut(action, value) => {
                let target_id = keys::global_id(&action);
                let mut changed = false;
                self.shared.update_scalars(|s| {
                    if keys::apply_global_change(s, action, value) {
                        save_settings(s);
                        changed = true;
                    }
                });
                if changed {
                    let updated = self.shared.read(|s| s.clone());
                    let errors = keys::sync_os_global_shortcuts(&updated);
                    if let Some(bern::global_shortcut::RegisterError::Taken { keys: taken, .. }) =
                        errors.into_iter().find(|e| {
                            matches!(e, bern::global_shortcut::RegisterError::Taken { id, .. } if id == target_id)
                        })
                    {
                        self.shared.update_scalars(|s| {
                            keys::push_notice(
                                s,
                                ShortcutNotice::GlobalSystemTaken {
                                    keys: keys::display(&taken),
                                },
                            );
                        });
                    }
                }
            }
            Job::ResetGlobalShortcut(action) => {
                let target_id = keys::global_id(&action);
                let mut changed = false;
                self.shared.update_scalars(|s| {
                    if keys::reset_global_one(s, action) {
                        save_settings(s);
                        changed = true;
                    }
                });
                if changed {
                    let updated = self.shared.read(|s| s.clone());
                    let errors = keys::sync_os_global_shortcuts(&updated);
                    if let Some(bern::global_shortcut::RegisterError::Taken { keys: taken, .. }) =
                        errors.into_iter().find(|e| {
                            matches!(e, bern::global_shortcut::RegisterError::Taken { id, .. } if id == target_id)
                        })
                    {
                        self.shared.update_scalars(|s| {
                            keys::push_notice(
                                s,
                                ShortcutNotice::GlobalSystemTaken {
                                    keys: keys::display(&taken),
                                },
                            );
                        });
                    }
                }
            }
            Job::ResetGlobalShortcuts => {
                self.shared.update_scalars(|s| {
                    keys::reset_global_all(s);
                    save_settings(s);
                });
                let updated = self.shared.read(|s| s.clone());
                let _ = keys::sync_os_global_shortcuts(&updated);
            }
            Job::TriggerGlobalShortcut(action) => match action {
                GlobalKeyAction::PlayPause => self.handle(Job::Toggle),
                GlobalKeyAction::PreviousSong => self.handle(Job::Previous),
                GlobalKeyAction::NextSong => self.handle(Job::Next),
                GlobalKeyAction::VolumeUp => self.handle(Job::StepVolume(true)),
                GlobalKeyAction::VolumeDown => self.handle(Job::StepVolume(false)),
                GlobalKeyAction::Mute => self.handle(Job::ToggleMute),
                GlobalKeyAction::NextMode => self.handle(Job::NextMode),
                GlobalKeyAction::ToggleLike => {
                    if self.shared.read(|s| s.netease && s.login == Login::In) {
                        self.handle(Job::ToggleLike);
                    }
                }
                GlobalKeyAction::DesktopLyrics => {
                    let (supported, shown) =
                        self.shared.read(|s| (s.desktop_lyrics_supported, s.desktop_lyrics));
                    if supported {
                        self.handle(Job::SetDesktopLyrics(!shown));
                    }
                }
                GlobalKeyAction::MiniWindow => {
                    if self.shared.read(|s| s.mini_window_supported) {
                        self.handle(Job::ToggleMiniWindow);
                    }
                }
            },
            Job::Seek(progress) => {
                let length = self.shared.read(|s| s.current.as_ref().map_or(0.0, |song| song.seconds));
                let target = progress.clamp(0.0, 1.0) * length;
                if self.left_at.is_some() {
                    return self.show_left(target, true);
                }
                self.audio.seek(target);
                self.show_now_playing(Some(target));
                self.moved_to(target);
                if self.paused {
                    self.resume.place(self.at, target);
                }
                self.report_to_room(true);
            }
            Job::SeekLine(key) => {
                if let Some(line) = self.lines.get(key as usize) {
                    let time = line.time;
                    if self.left_at.is_some() {
                        self.show_left(time, true);
                        return self.toggle();
                    }
                    self.audio.seek(time);
                    self.show_now_playing(Some(time));
                    self.moved_to_line(time, Some(key));
                    self.report_to_room(true);
                    self.scrolling = false;
                    self.settle(Some(key));
                    if self.paused {
                        self.toggle();
                    }
                }
            }
            Job::Browse(active) => {
                self.scrolling = active;
                if active {
                    if !self.shared.read(|s| s.browsing) {
                        self.shared.update_lyrics_line(|s| {
                            s.browsing = true;
                            dress(&mut s.lyrics, s.line, true);
                        });
                    }
                } else {
                    self.scrolled_at = Instant::now();
                }
            }
            Job::Volume(volume) => self.set_volume(volume),
            Job::StepVolume(up) => {
                let volume = self.shared.read(|s| s.volume);
                self.set_volume((volume + if up { 5.0 } else { -5.0 }).clamp(0.0, 100.0));
            }
            Job::ToggleMute => {
                let volume = self.shared.read(|s| s.volume);
                if volume >= 1.0 {
                    self.unmuted = volume;
                    self.set_volume(0.0);
                } else {
                    self.set_volume(self.unmuted.max(5.0));
                }
            }
            Job::DismissError => self.shared.update(|s| s.has_error = false),
            Job::AddFolder(url) => {
                self.ensure_library(false);
                if !self.library.folders.iter().any(|folder| folder.url == url) {
                    self.library.folders.push(local::Folder::new(url));
                    self.library.save();
                    self.publish_library();
                    self.rescan();
                }
            }
            Job::RemoveFolder(index) => {
                self.ensure_library(false);
                if index < self.library.folders.len() {
                    let folder = self.library.folders.remove(index);
                    self.library.tracks.retain(|track| track.folder != folder.url);
                    self.library.save();
                    self.publish_library();
                }
            }
            Job::AutoScanLocal => {
                self.ensure_library(false);
                self.auto_scan_local();
            }
            Job::Rescan => {
                self.ensure_library(false);
                self.initial_rescan_done = true;
                self.rescan();
            }
            Job::RefuseFolder => self.shared.update(|s| {
                s.folder_refused = true;
                s.folder_refused_key += 1;
            }),
            Job::Naming(naming) => {
                if naming {
                    let can_netease = self.shared.read(|s| s.netease && s.login == Login::In);
                    if can_netease {
                        self.ensure_playlists();
                    }
                    self.shared.update(|s| {
                        s.naming_local = !can_netease;
                        s.naming = true;
                    });
                } else {
                    self.shared.update(|s| s.naming = false);
                }
            }
            Job::BeginNamingLocal => {
                self.shared.update(|s| {
                    s.naming_local = true;
                    s.naming = true;
                });
            }
            Job::SetNamingLocal(local) => {
                self.shared.update(|s| {
                    s.naming_local = if s.netease && s.login == Login::In { local } else { true };
                });
            }
            Job::ScanRead { tracks, done, total } => {
                self.ensure_downloaded();
                // Songs come in as they are read and can be played at once.
                let places: HashMap<String, usize> =
                    self.library.tracks.iter().enumerate().map(|(i, track)| (track.url.clone(), i)).collect();
                let folders = &self.library.folders;
                let mut tracks = tracks;
                self.downloaded_origins(&mut tracks);
                for track in tracks.into_iter().filter(|track| folders.iter().any(|folder| track.folder == folder.url)) {
                    match places.get(&track.url) {
                        Some(&i) => self.library.tracks[i] = track,
                        None => self.library.tracks.push(track),
                    }
                }
                self.shared.update(|s| {
                    s.scan_done = done as i64;
                    s.scan_total = total as i64;
                });
                if done == total || self.shown_at.elapsed() >= Duration::from_secs(1) {
                    self.shown_at = Instant::now();
                    self.publish_library();
                }
            }
            Job::Scanned(mut library) => {
                self.ensure_downloaded();
                self.downloaded_origins(&mut library.tracks);
                // Folders added or removed while it read stay as they are now.
                let folders = self.library.folders.clone();
                let default_music_seeded = self.library.default_music_seeded;
                self.library = local::Library {
                    tracks: library.tracks.into_iter().filter(|track| folders.iter().any(|folder| track.folder == folder.url)).collect(),
                    folders,
                    default_music_seeded,
                };
                self.library.save();
                self.scanning = false;
                self.shared.update(|s| {
                    s.scanning = false;
                    s.scan_done = 0;
                    s.scan_total = 0;
                });
                self.publish_library();
                if std::mem::take(&mut self.scan_again) {
                    self.rescan();
                } else {
                    let library = self.library.clone();
                    tokio::task::spawn_blocking(move || local::tidy_covers(&library));
                    self.match_library();
                }
            }
            Job::Artwork { token, path } => {
                if token == self.token {
                    let artwork = MediaSource::new(local::file_url(&path));
                    self.shared.update(|s| {
                        if let Some(current) = s.current.as_mut() {
                            current.artwork = artwork;
                        }
                    });
                    if let Ok(bytes) = std::fs::read(&path) {
                        self.now_artwork = Some((token, Arc::new(bytes)));
                        self.show_now_playing(None);
                    }
                }
            }
            Job::NowArtwork { token, bytes } => {
                if token == self.token {
                    self.now_artwork = Some((token, bytes));
                    self.show_now_playing(None);
                }
            }
            Job::SetLoudnessEnabled(on) => {
                if !on { self.normalization.cancel_measurements(); }
                self.shared.update(|s| { s.loudness_enabled = on; save_settings(s); });
                self.tell_loudness();
            }
            Job::SetLoudnessProvider(id) => {
                if id.is_empty() || self.plugins.has_permission(&id, "audio_gain") {
                    self.shared.update(|s| { s.loudness_provider = id; save_settings(s); });
                    self.tell_loudness();
                }
            }
            Job::SetPluginBool(id, key, value) => self.change_plugin_setting(&id, &key, json!(value)),
            Job::SetPluginChoice(id, key, value) => self.change_plugin_setting(&id, &key, json!(value)),
            Job::SetPluginNumberPosition(id, key, position) => self.change_plugin_number(&id, &key, position),
            Job::OpenPluginActions(song, player) => self.open_plugin_actions(song, player),
            Job::ClosePluginActions(token) => self.close_plugin_actions(token),
            Job::RunPluginAction(id, action, token) => self.run_plugin_action(&id, &action, token),
            Job::SetPluginEnabled(id, on) => {
                if let Err(message) = self.plugins.set_running(&id, on) {
                    self.shared.fail(message);
                    return self.publish_plugins();
                }
                self.enabled_plugins.retain(|enabled| *enabled != id);
                if on {
                    self.enabled_plugins.push(id.clone());
                    self.greet_plugins();
                } else {
                    self.hide_plugin_overlays(&id);
                }
                self.publish_plugins();
                if id == audio::av3a::PLUGIN_ID {
                    self.sync_av3a_plugin(on);
                }
                self.shared.update(|s| save_settings(s));
            }
            Job::RemovePlugin(id) => {
                let _ = self.plugins.set_running(&id, false);
                self.hide_plugin_overlays(&id);
                self.enabled_plugins.retain(|enabled| *enabled != id);
                if id == audio::av3a::PLUGIN_ID {
                    audio::av3a::set_enabled(false);
                }
                plugins::remove(&id);
                self.publish_plugins();
                self.shared.update(|s| save_settings(s));
            }
            Job::OpenAccount => {
                self.ensure_online();
                if self.uid <= 0 {
                    return self.shared.fail("登录后才能看账号");
                }
                self.cancel_open_for_leave();
                self.shared.update(|s| {
                    if !s.account_busy {
                        s.account_notice.clear();
                    }
                });
                self.push(Detail::Account, self.uid);
                self.load_profile();
            }
            Job::ProfileRead(read) => {
                let read = *read;
                if read.profile.as_ref().is_some_and(|p| p.id != self.uid) {
                    return;
                }
                self.top_all = read.top_all;
                self.top_week = read.top_week;
                self.report_urls = read.report_urls;
                if read.profile.is_some() {
                    self.profile_gender = read.gender;
                    self.profile_birthday = read.birthday;
                    self.profile_province = read.province;
                    self.profile_city = read.city;
                }
                self.shared.update(|s| {
                    if let Some(member) = read.member {
                        s.member = member;
                    }
                    if let Some(profile) = read.profile {
                        s.account_scroll_key = scroll_key("account", profile.id);
                        s.profile = Some(profile);
                        s.profile_gender = read.gender;
                    }
                    s.has_listen_years = !read.years.is_empty();
                    s.listen_years = read.years;
                    s.has_medals = !read.medals.is_empty();
                    s.medals = read.medals;
                    s.medal_count = read.medal_count;
                });
                self.show_top_songs();
            }
            Job::SetTopRange(range) => {
                self.shared.update(|s| s.top_range = range);
                self.show_top_songs();
            }
            Job::SetOnClose(action) => self.shared.update(|s| {
                s.on_close = action;
                save_settings(s);
            }),
            Job::SetAnnualReport(on) => self.shared.update(|s| {
                s.annual_report = on;
                save_settings(s);
            }),
            Job::OpenReport(year) => {
                if self.uid <= 0 {
                    return self.shared.fail("登录后才能看年度听歌报告");
                }
                let Some(url) = self.report_urls.get(&year).cloned() else {
                    return self.shared.fail("暂时找不到这一年的年度听歌报告");
                };
                let Some(cookie) = enji_kit::cookie().or_else(store::cookie) else {
                    return self.shared.fail("登录后才能看年度听歌报告");
                };
                let file = match store::write_report_cookie_file(&cookie) {
                    Ok(path) => path.to_string_lossy().to_string(),
                    Err(e) => return self.shared.fail(format!("无法准备年度听歌报告凭据：{e}")),
                };
                self.pause_playback();
                #[cfg(target_os = "ios")]
                self.audio.allow_webview_audio();
                self.shared.update(|s| {
                    s.report_url = url;
                    s.cookie_file = file;
                });
            }
            Job::CloseReport => {
                let was_open = self.shared.read(|s| !s.report_url.is_empty());
                self.shared.update(|s| {
                    s.report_url.clear();
                    s.cookie_file.clear();
                });
                store::clear_report_cookie_file();
                #[cfg(target_os = "ios")]
                if was_open {
                    self.audio.restore_playback_session();
                }
                #[cfg(not(target_os = "ios"))]
                let _ = was_open;
            }
            Job::SetPluginsOpen(open) => {
                self.shared.update(|s| s.plugins_open = open);
                if open {
                    self.handle(Job::LoadOffers);
                }
            }
            Job::LoadOffers => {
                if self.shared.read(|s| s.offers_loading) { return; }
                self.shared.update(|s| s.offers_loading = true);
                let jobs = self.jobs.clone();
                tokio::spawn(async move {
                    let mut found = Vec::new();
                    let mut error = None;
                    for index in plugins::indexes() {
                        let text = if index.starts_with("http://") || index.starts_with("https://") {
                            match plugins::download::read_index(&index).await {
                                Ok(text) => text,
                                Err(e) => {
                                    error.get_or_insert(e);
                                    String::new()
                                }
                            }
                        } else {
                            match std::fs::read_to_string(&index) {
                                Ok(text) => text,
                                Err(e) => {
                                    error.get_or_insert_with(|| e.to_string());
                                    String::new()
                                }
                            }
                        };
                        found.extend(plugins::listings(&index, &text));
                    }
                    let _ = jobs.send(Job::Offers(found, error));
                });
            }
            Job::Offers(listings, error) => {
                if listings.is_empty() {
                    self.shared.fail(error.unwrap_or_else(|| "连不上插件商店，稍后再试".into()));
                }
                self.listings = listings;
                self.shared.update(|s| s.offers_loading = false);
                self.publish_plugins();
            }
            Job::InstallPlugin(id) => {
                let Some(listing) = self.listings.iter().find(|listing| listing.pack.id == id).cloned() else { return };
                if let Err(message) = listing.pack.check_compatibility() { return self.shared.fail(message); }
                let jobs = self.jobs.clone();
                tokio::spawn(async move {
                    let package = if listing.package.starts_with("http://") || listing.package.starts_with("https://") {
                        plugins::download::read_package(
                            &listing.package,
                            &listing.pack,
                            listing.sha256.as_deref(),
                        )
                        .await
                    } else {
                        std::fs::read(&listing.package).map_err(|e| e.to_string())
                    };
                    let result = package
                        .map_err(|e| format!("下载插件「{}」失败：{e}", listing.pack.name))
                        .and_then(|bytes| plugins::unpack_for(&bytes, &listing.pack));
                    let _ = jobs.send(Job::PluginInstalled(result));
                });
            }
            Job::ImportPlugin(url) => {
                let jobs = self.jobs.clone();
                tokio::task::spawn_blocking(move || {
                    let result = bern::files::open(&url)
                        .map_err(|e| format!("打不开插件包：{}", e.message))
                        .and_then(|mut file| {
                            let mut bytes = Vec::new();
                            file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
                            Ok(bytes)
                        })
                        .and_then(|bytes| plugins::unpack(&bytes));
                    let _ = jobs.send(Job::PluginInstalled(result));
                });
            }
            Job::PluginInstalled(result) => match result {
                Ok(pack) => {
                    // A running plugin starts again in its new version.
                    if self.enabled_plugins.contains(&pack.id) {
                        let authorized = plugin_api::writes_granted(&pack, |permission| self.plugins.has_permission(&pack.id, permission));
                        let _ = self.plugins.set_running(&pack.id, false);
                        self.hide_plugin_overlays(&pack.id);
                        if !authorized {
                            self.enabled_plugins.retain(|id| id != &pack.id);
                            self.publish_plugins();
                            self.shared.update(|s| save_settings(s));
                            return self.shared.tell(format!("插件「{}」申请了新的播放权限，请查看权限后重新启用", pack.name));
                        }
                        if let Err(message) = self.plugins.set_running(&pack.id, true) {
                            self.shared.fail(message);
                        }
                        self.greet_plugins();
                    }
                    self.shared.tell(format!("已安装插件「{}」{}", pack.name, pack.version));
                    if pack.id == audio::av3a::PLUGIN_ID {
                        self.fetch_av3a_assets(true);
                    }
                    self.publish_plugins();
                }
                Err(message) => self.shared.fail(message),
            },
            Job::Av3aAssetsReady(result) => {
                audio::av3a::set_downloading(false);
                match result {
                    Ok(()) => {
                        audio::av3a::set_last_error(None);
                        if audio::av3a::is_enabled() {
                            self.shared.tell("臻音全景声（AV3A）解码数据已就绪");
                        } else {
                            self.shared.tell("臻音全景声（AV3A）解码数据已下载，开启插件后即可使用");
                        }
                    }
                    Err(message) => {
                        audio::av3a::set_last_error(Some(message.clone()));
                        self.shared.fail(format!("下载臻音全景声解码数据失败：{message}"));
                    }
                }
            }
            Job::BeginMatching(source, index) => self.begin_matching(source, index),
            Job::CancelMatching => self.shared.update(|s| s.matching = None),
            Job::SearchMatching(text) => {
                if !text.trim().is_empty() && self.shared.read(|s| s.matching.is_some()) {
                    self.find_candidates(text.trim().to_string(), String::new());
                }
            }
            Job::ChooseMatch(id) => {
                let chosen = self.shared.read(|s| s.match_candidates.iter().find(|song| song.id == id).cloned());
                if let Some(chosen) = chosen {
                    let found = Found {
                        id: chosen.id,
                        album: chosen.album_id,
                        artist: chosen.artist_id,
                        cover: chosen.cover.url.split('?').next().unwrap_or("").to_string(),
                    };
                    self.set_match(Some(found), "manual");
                }
            }
            Job::Unmatch => self.set_match(None, "manual"),
            Job::Matched { url, found } => {
                if let Some(found) = found
                    && let Some(track) = self.library.tracks.iter_mut().find(|track| track.url == url)
                {
                    apply_match(track, found, "auto");
                }
                let done = self.shared.read(|s| s.match_done) + 1;
                self.shared.update(|s| s.match_done = done);
                if done % 10 == 0 {
                    self.library.save();
                    self.publish_library();
                }
            }
            Job::MatchingDone => {
                self.auto_matching = false;
                self.shared.update(|s| s.auto_matching = false);
                self.library.save();
                self.publish_library();
            }
            Job::PlayNext(source, index) => {
                self.ensure_source(&source);
                if let Some(song) = self.song_at(&source, index) {
                    let was_empty = self.queue.is_empty();
                    let at = if was_empty { 0 } else { self.at + 1 };
                    if !was_empty {
                        self.play_next_count += 1;
                        if self.shuffling() {
                            self.shuffle.insert_next(self.queue.len(), self.at, at);
                        }
                    }
                    self.queue.insert(at, song);
                    if was_empty {
                        self.at = 0;
                        self.start(0);
                    } else {
                        self.queue_edited();
                        self.shared.tell("将在下一首播放");
                    }
                }
            }
            Job::AddToQueue(source, index) => {
                self.ensure_source(&source);
                if let Some(song) = self.song_at(&source, index) {
                    let was_empty = self.queue.is_empty();
                    self.queue.push(song);
                    if was_empty {
                        self.at = 0;
                    }
                    if self.shuffling() {
                        self.shuffle.generate(self.queue.len(), self.at);
                    }
                    if was_empty {
                        self.start(0);
                    } else {
                        self.queue_edited();
                        self.shared.tell("已加入播放队列");
                    }
                }
            }
            Job::RemoveFromQueue(index) => {
                if index < self.queue.len() && index != self.at {
                    self.queue.remove(index);
                    if up_next::range(self.at, self.play_next_count).contains(&index) {
                        self.play_next_count -= 1;
                    }
                    if index < self.at {
                        self.at -= 1;
                    }
                    // The order no longer fits the queue: publishing it
                    // shuffles anew, as Misuzu Music does.
                    self.queue_edited();
                }
            }
            Job::ClearPlayNext => {
                if self.play_next_count > 0 {
                    up_next::discard(&mut self.queue, &mut self.shuffle.order, up_next::range(self.at, self.play_next_count));
                    self.play_next_count = 0;
                    self.queue_edited();
                }
            }
            Job::RemoveHistory(index) => {
                self.ensure_history();
                let id = self.shared.read(|s| s.history.get(index).map(|played| played.song.id));
                if let Some(id) = id {
                    self.history.retain(|entry| entry.song.id != id);
                    self.save_history();
                }
            }
            Job::ClearHistory => {
                self.ensure_history();
                let netease = self.shared.read(|s| s.netease);
                // With NetEase off only the local songs show, and only they go.
                self.history.retain(|entry| !netease && entry.song.file.is_empty());
                self.save_history();
            }
            Job::ChoosePlaylist(source, index) => {
                self.ensure_source(&source);
                if self.shared.read(|s| s.netease && s.login == Login::In) {
                    self.ensure_playlists();
                }
                let Some(song) = self.song_at(&source, index) else { return };
                if song.id == 0 && song.file.is_empty() {
                    return;
                }
                self.shared.update(|s| s.adding = Some(song));
            }
            Job::ChooseCurrentPlaylist => {
                if self.shared.read(|s| s.netease && s.login == Login::In) {
                    self.ensure_playlists();
                }
                let Some(song) = self.shared.read(|s| s.current.clone()) else { return };
                if song.id == 0 && song.file.is_empty() {
                    return;
                }
                self.shared.update(|s| s.adding = Some(song));
            }
            Job::CancelChoosing => self.shared.update(|s| s.adding = None),
            Job::AddToPlaylist(id) => self.add_to_playlist(id),
            Job::RemoveFromPlaylist(index) => self.remove_from_playlist(index),
            Job::CreatePlaylist(name) => self.create_playlist(name),
            Job::AskDelete(id) => {
                let target = if crate::playlists::is_local(id) && !crate::playlists::is_local_liked(id) {
                    self.local_playlists.summary(id)
                } else {
                    self.shared.read(|s| {
                        s.mine
                            .iter()
                            .find(|list| list.id == id && list.owned && !list.liked)
                            .cloned()
                    })
                };
                self.shared.update(|s| s.deleting = target);
            }
            Job::CancelDelete => self.shared.update(|s| s.deleting = None),
            Job::ConfirmDelete => self.delete_playlist(),
            Job::AskDeleteDownload { url, title } => {
                self.ensure_downloaded();
                let url = store::relocate_file_url(&url).unwrap_or(url);
                if self.downloaded.is_managed(&url) {
                    self.shared.update(|s| {
                        s.delete_download_url = url;
                        s.delete_download_title = title;
                        s.delete_download_open = true;
                    });
                }
            }
            Job::CancelDeleteDownload => self.shared.update(|s| {
                s.delete_download_open = false;
                s.delete_download_url.clear();
                s.delete_download_title.clear();
            }),
            Job::ConfirmDeleteDownload => self.delete_download(),
            Job::PlayPlaylist(id) => {
                if self.base_is_default_library
                    && self.details.base.first() != Some(&(Detail::Playlist, id))
                {
                    self.base_is_default_library = false;
                    self.default_library_bg_failed = None;
                    self.details.base.clear();
                    let overlay_detail = self.details.overlay_detail();
                    self.shared.update(|s| {
                        s.detail = Detail::Page;
                        s.overlay_detail = overlay_detail;
                        s.detail_default_library = false;
                    });
                }
                self.play_opened = Some(id);
                self.open(id, None);
            }
            Job::Fail(message) => self.shared.fail(message),
            Job::SetSleepTimer(minutes) => self.set_sleep_timer(minutes),
            Job::SetSleepTimerCustom(text) => self.set_sleep_timer_custom(text),
            Job::SetSleepTimerEndOfTrack => self.set_sleep_timer_end_of_track(),
            Job::ClearSleepTimer => self.clear_sleep_timer(),
            Job::EnsureFonts => self.ensure_system_fonts(),
            Job::SystemFontsLoaded { available, fonts } => {
                self.system_fonts_loading = false;
                self.system_fonts_loaded = true;
                self.system_fonts = fonts;
                let system_fonts = self.system_fonts.clone();
                self.shared.update(|s| {
                    s.fonts_available = available;
                    s.font_options = fonts::build_options(
                        &s.custom_fonts,
                        &system_fonts,
                        &[&s.ui_font, &s.lyric_font, &s.track_font],
                    );
                });
            }
            Job::EnsureLocal(scan) => self.ensure_library(scan),
            Job::EnsureHistory => self.ensure_history(),
            Job::EnsureLyrics => self.ensure_left_lyrics(),
            Job::EnsureQueueCovers => self.prefetch_queue_covers(),
            Job::EnsureOnline => self.ensure_online(),
            Job::EnsurePlaylists => self.ensure_playlists(),
            Job::SetSongs(source, songs) => match source {
                Source::Daily => self.daily = songs,
                Source::Search => self.results = songs,
                Source::LocalResults => self.local_results = songs,
                // The core's own lists are its own.
                _ => {}
            },
            Job::Opened(id) => {
                // A list just opened is likely played from its top.
                let top = self.shared.read(|s| s.opened_songs.first().cloned());
                crate::covers::prefetch(self.http(), &top.into_iter().collect::<Vec<_>>());
                if self.play_opened == Some(id) {
                    self.play_opened = None;
                    let _ = self.jobs.send(Job::Play(Source::Playlist, 0));
                }
            }
            Job::PlaylistCached { id, generation, entry } => {
                if generation != self.open_generation {
                    return;
                }
                let entry = *entry;
                self.kept.lock().unwrap_or_else(|e| e.into_inner()).insert((self.uid, id), entry.clone());
                let uid = self.uid;
                let mut shown = false;
                let track_ids = &self.opened_track_ids;
                self.shared.update(|s| {
                    if s.opened.as_ref().is_some_and(|p| p.id == id) {
                        show_opened(s, id, &entry.info, entry.songs, uid);
                        s.opened_has_current = opened_has_current_in(s, track_ids);
                        shown = true;
                    }
                });
                if shown {
                    let _ = self.jobs.send(Job::Opened(id));
                    self.fulfill_pending_playlist_locate();
                }
            }
            Job::PlaylistOutline { id, generation, info, total, track_ids } => {
                if generation != self.open_generation {
                    return;
                }
                self.opened_track_ids = track_ids;
                let uid = self.uid;
                let track_ids = &self.opened_track_ids;
                self.shared.update(|s| {
                    if s.opened.as_ref().is_some_and(|p| p.id == id) {
                        show_opened_meta(s, id, &info, uid);
                        if s.opened_loading {
                            s.opened_total = total as i64;
                        }
                        s.opened_has_current = opened_has_current_in(s, track_ids);
                    }
                });
            }
            Job::PlaylistBatch(batch) => self.handle_playlist_batch(*batch),
            Job::PlaylistUnchanged { id, generation, info, changed } => {
                if generation != self.open_generation {
                    return;
                }
                self.open_task = None;
                self.open_incomplete = None;
                self.opened_track_ids.clear();
                if let Some(entry) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&(self.uid, id)) {
                    entry.changed = changed;
                    entry.info = info.clone();
                }
                let uid = self.uid;
                let track_ids = &self.opened_track_ids;
                self.shared.update(|s| {
                    if s.opened.as_ref().is_some_and(|p| p.id == id) {
                        show_opened_meta(s, id, &info, uid);
                        s.opened_loading = false;
                        s.opened_more = false;
                        s.opened_loaded = s.opened_songs.len() as i64;
                        s.opened_total = s.opened_songs.len() as i64;
                        s.opened_has_current = opened_has_current_in(s, track_ids);
                    }
                });
                self.fulfill_pending_playlist_locate();
            }
            Job::PlaylistLoadEnded { id, generation } => {
                if generation != self.open_generation {
                    return;
                }
                self.open_task = None;
                self.open_incomplete = None;
                self.opened_track_ids.clear();
                let track_ids = &self.opened_track_ids;
                self.shared.update(|s| {
                    if s.opened.as_ref().is_some_and(|p| p.id == id) {
                        s.opened_loading = false;
                        s.opened_more = false;
                        s.opened_has_current = opened_has_current_in(s, track_ids);
                    }
                });
                self.fulfill_pending_playlist_locate();
            }
            Job::PlaylistFailed { id, generation, message } => {
                if generation != self.open_generation {
                    return;
                }
                self.open_task = None;
                self.open_incomplete = None;
                self.opened_track_ids.clear();
                let track_ids = &self.opened_track_ids;
                self.shared.update(|s| {
                    if s.opened.as_ref().is_some_and(|p| p.id == id) {
                        s.opened_loading = false;
                        s.opened_more = false;
                        s.opened_has_current = opened_has_current_in(s, track_ids);
                    }
                });
                self.fulfill_pending_playlist_locate();
                let silent_bg_default = self.base_is_default_library
                    && !self.on_library_page
                    && self.details.base.first() == Some(&(Detail::Playlist, id));
                if silent_bg_default {
                    self.default_library_bg_failed = Some(id);
                } else {
                    self.shared.fail(format!("歌单加载失败：{message}"));
                }
            }
            Job::SetNetease(on) => {
                let opened_local = self
                    .shared
                    .read(|s| s.opened.as_ref().is_some_and(|p| crate::playlists::is_local(p.id)));
                let base_local = self
                    .details
                    .base
                    .first()
                    .is_some_and(|(kind, id)| *kind == Detail::Playlist && crate::playlists::is_local(*id));
                if !on && !opened_local {
                    self.cancel_open();
                    self.open_incomplete = None;
                    self.clear_opened_locate_state();
                }
                if !on && self.base_is_default_library && !base_local {
                    self.base_is_default_library = false;
                    self.default_library_bg_failed = None;
                    self.details.base.clear();
                }
                let base_detail = self.details.base_detail();
                self.shared.update(|s| {
                    s.netease = on;
                    if !on {
                        s.detail = base_detail;
                        if !base_local {
                            s.detail_default_library = false;
                        }
                        s.artist_picker_open = false;
                        s.album_comments_open = false;
                        if !opened_local {
                            s.opened = None;
                            s.opened_scroll_key.clear();
                            s.opened_loading = false;
                            s.opened_more = false;
                            s.opened_loaded = 0;
                            s.opened_total = 0;
                            s.opened_has_current = false;
                            s.opened_locating = false;
                        }
                    }
                    save_settings(s);
                });
                self.sync_current_liked();
                let updated_for_keys = self.shared.read(|s| s.clone());
                let _ = keys::sync_os_global_shortcuts(&updated_for_keys);
                if !on {
                    self.reset_album_extras();
                    if self.in_heart_mode() {
                        self.set_mode(PlayMode::RepeatAll);
                    }
                    self.invalidate_panel(Panel::Comments);
                    self.invalidate_panel(Panel::Details);
                    self.ensure_library(false);
                }
                if self.history_loaded {
                    self.publish_history();
                }
                if on {
                    if store::cookie().is_some() && (self.uid == 0 || self.account_sync_pending) {
                        self.account_sync_pending = false;
                        self.fetch_account(false);
                    } else if self.playlists_requested || self.on_library_page {
                        self.playlists_pending = false;
                        self.refresh();
                    }
                    if self.uid > 0
                        && self.details.base.is_empty()
                        && !self.details.overlay_active
                        && let Some(id) = self.configured_default_playlist()
                    {
                        self.open_default_library(id);
                    }
                    if self.library_loaded {
                        self.match_library();
                    }
                }
            }
            Job::SetOnlineInfo(on) => {
                self.shared.update(|s| {
                    s.online_info = on;
                    save_settings(s);
                });
                if self.library_loaded {
                    self.match_library();
                }
            }
            Job::LocalInfo { token, lines, cover } => {
                if token != self.token {
                    return;
                }
                if !lines.is_empty() && self.lines.is_empty() {
                    let shown = shown_lines(&lines);
                    self.lines = lines;
                    let initial_line = if self.position > 0.0 { line_at(&self.lines, self.position) } else { 0 };
                    self.shared.update(|s| {
                        s.has_lyrics = true;
                        s.lyrics = shown;
                        s.line = initial_line;
                        dress(&mut s.lyrics, initial_line, s.browsing);
                        sung(s);
                        s.scroll_to = initial_line;
                        s.scroll_tick += 1;
                    });
                    if self.position > 0.0 {
                        let lit = self.lit_of(initial_line);
                        let position = self.position;
                        let frozen = self.paused || self.left_at.is_some();
                        self.shared.live(|live| {
                            live.lit = lit;
                            live.clock = position;
                            if frozen {
                                live.since = 0.0;
                            }
                        });
                    }
                    self.tell_lyrics();
                    self.desktop_lyrics();
                    self.speaker_lyrics();
                }
                if !cover.is_empty() {
                    if let Some(song) = self.queue.get(self.at).cloned() {
                        self.ensure_library(false);
                        if let Some(track) = self.library.tracks.iter_mut().find(|track| track.url == song.file) {
                            track.online_cover = cover.clone();
                            self.library.save();
                        }
                        self.shared.update(|s| {
                            if let Some(current) = s.current.as_mut() {
                                current.cover = convert::cover(&cover, 200);
                                current.artwork = convert::cover(&cover, 800);
                            }
                        });
                        self.publish_library();
                    }
                }
            }
            Job::SourcePrepared { token, level } => {
                if token == self.token {
                    self.normalization.prepare(level);
                    self.tell_loudness();
                }
            }
            Job::SourceComplete { token, stream } => {
                if token == self.token && self.shared.read(|s| s.loudness_enabled) {
                    let seconds = self.shared.read(|s| s.current.as_ref().map_or(0.0, |song| song.seconds));
                    self.normalization.analyze(token, stream, seconds, &self.jobs);
                    self.tell_loudness();
                }
            }
            Job::SourceIncomplete { token } => {
                if token == self.token {
                    self.normalization.incomplete();
                    self.tell_loudness();
                }
            }
            Job::SourceMeasured { token, key, fallback_key, info } => {
                self.normalization.measured(token == self.token, key, fallback_key, info);
                if token == self.token { self.tell_loudness(); }
            }
            Job::Ready { token, stream, preview, lines, format } => {
                if token != self.token {
                    stream.cancel();
                    return;
                }
                self.failures = 0;
                let start_paused = self.paused;
                self.stream = Some(stream.clone());
                let gain = self.shared.read(|s| self.normalization.gain_for_play(s.loudness_enabled, &s.loudness_provider));
                self.audio.play(token, stream, gain);
                let from = self.start_at.take().unwrap_or(0.0);
                if from > 0.0 {
                    self.audio.seek(from);
                    self.moved_to(from);
                }
                if start_paused {
                    self.audio.pause();
                    #[cfg(target_os = "ios")]
                    if self.shared.read(|s| !s.report_url.is_empty()) {
                        self.audio.allow_webview_audio();
                    }
                    self.resume.place(self.at, from);
                    self.shared.live(|live| {
                        live.since = 0.0;
                    });
                }
                if let Some(song) = self.queue.get(self.at).cloned() {
                    self.record(song);
                }
                // A local lookup can finish while its audio file is opening. Do not erase
                // those lines with an empty Ready payload.
                if !lines.is_empty() {
                    self.lines = lines;
                    self.tell_lyrics();
                }
                let initial_line = if from > 0.0 { line_at(&self.lines, from) } else { 0 };
                let shown = shown_lines(&self.lines);
                self.shared.update(|s| {
                    s.buffering = false;
                    s.playing = !start_paused;
                    s.preview = preview;
                    if !format.is_empty() {
                        s.format = format;
                    }
                    s.has_lyrics = !shown.is_empty();
                    s.lyrics = shown;
                    s.line = initial_line;
                    s.browsing = false;
                    dress(&mut s.lyrics, initial_line, false);
                    sung(s);
                    s.scroll_to = initial_line;
                    s.scroll_tick += 1;
                });
                if from > 0.0 {
                    let lit = self.lit_of(initial_line);
                    self.shared.live(|live| {
                        live.lit = lit;
                        live.clock = from;
                        live.since = 0.0;
                    });
                }
                self.tell_playback();
                self.show_now_playing(Some(from));
                self.desktop_lyrics();
                self.speaker_lyrics();
            }
            Job::Format { token, format } => {
                if token == self.token {
                    self.shared.update(|s| s.format = format);
                }
            }
            Job::Failed { token, message } => {
                if token != self.token {
                    return;
                }
                self.shared.update(|s| {
                    s.buffering = false;
                    s.playing = false;
                });
                self.normalization.incomplete();
                self.tell_playback();
                self.tell_loudness();
                self.show_now_playing(None);
                self.speaker_lyrics();
                self.shared.fail(message);
                self.failures += 1;
                if self.failures < 5 && self.queue.len() > 1 {
                    self.advance(true, false);
                }
            }
        }
    }

    fn set_volume(&mut self, volume: f64) {
        if !volume.is_finite() {
            return;
        }
        let volume = volume.clamp(0.0, 100.0).round() + 0.0;
        if self.shared.read(|s| s.volume == volume) {
            return;
        }
        if volume >= 1.0 {
            self.unmuted = volume;
        }
        self.audio.volume((volume / 100.0) as f32);
        self.shared.update(|s| {
            s.volume = volume;
            save_settings(s);
        });
    }

    // MARK: Local music, history and the queue

    fn http(&self) -> &reqwest::Client {
        self.http.get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)")
                .pool_max_idle_per_host(2)
                .pool_idle_timeout(Duration::from_secs(15))
                .build()
                .unwrap_or_default()
        })
    }

    fn ensure_system_fonts(&mut self) {
        if self.system_fonts_loaded || self.system_fonts_loading {
            return;
        }
        self.system_fonts_loading = true;
        let jobs = self.jobs.clone();
        tokio::task::spawn_blocking(move || {
            let (available, fonts) = fonts::load_system_fonts();
            let _ = jobs.send(Job::SystemFontsLoaded { available, fonts });
        });
    }

    fn ensure_system_fonts_sync(&mut self) {
        if self.system_fonts_loaded {
            return;
        }
        let (available, fonts) = fonts::load_system_fonts();
        self.system_fonts_loading = false;
        self.system_fonts_loaded = true;
        self.system_fonts = fonts;
        let system_fonts = self.system_fonts.clone();
        self.shared.update(|s| {
            s.fonts_available = available;
            s.font_options = fonts::build_options(
                &s.custom_fonts,
                &system_fonts,
                &[&s.ui_font, &s.lyric_font, &s.track_font],
            );
        });
    }

    fn ensure_downloaded(&mut self) {
        if !self.downloaded_loaded {
            self.downloaded_loaded = true;
            self.downloaded = downloads::Index::load();
        }
    }

    fn ensure_library(&mut self, scan: bool) {
        if !self.library_loaded {
            self.library_loaded = true;
            self.ensure_downloaded();
            self.library = local::Library::load();
            #[cfg_attr(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "watchos"), allow(unused_mut))]
            let mut library_dirty = self.downloaded.apply_origins(&mut self.library.tracks);
            if let Some(folder) = store::phone_music_dir() {
                let _ = std::fs::create_dir_all(&folder);
                self.library.folders = vec![local::Folder::new(local::file_url(&folder))];
                self.shared.update(|s| s.phone_folder = folder.to_string_lossy().to_string());
            }
            #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "watchos")))]
            if !self.library.default_music_seeded {
                self.library.default_music_seeded = true;
                if let Some(music) = dirs::audio_dir().filter(|dir| dir.is_dir()) {
                    let url = local::file_url(&music);
                    if !self.library.folders.iter().any(|folder| folder.url == url) {
                        self.library.folders.push(local::Folder::new(url));
                    }
                }
                library_dirty = true;
            }
            if library_dirty {
                self.library.save();
            }
            self.publish_library();
        }
        if scan && !self.initial_rescan_done {
            self.initial_rescan_done = true;
            if self.library.tracks.is_empty() {
                self.rescan();
            }
        }
    }

    fn ensure_online(&mut self) {
        if self.account_sync_pending {
            self.account_sync_pending = false;
            if self.shared.read(|s| s.netease) && store::cookie().is_some() {
                self.fetch_account(false);
            }
        }
    }

    fn ensure_playlists(&mut self) {
        self.playlists_requested = true;
        self.ensure_online();
        if !self.account_sync_pending && self.playlists_pending && self.uid > 0 {
            self.playlists_pending = false;
            self.refresh();
        }
    }

    fn ensure_history(&mut self) {
        if !self.history_loaded {
            self.history_loaded = true;
            self.load_history();
        }
    }

    fn ensure_listens(&mut self) {
        if !self.listens_loaded {
            self.listens_loaded = true;
            self.listens = listens::Listens::load();
        }
    }

    fn ensure_source(&mut self, source: &Source) {
        match source {
            Source::Local => self.ensure_library(false),
            Source::History => self.ensure_history(),
            _ => {}
        }
    }

    fn ensure_left_lyrics(&mut self) {
        if self.left_lyrics_pending && self.left_at.is_some() && self.lines.is_empty() {
            self.left_lyrics_pending = false;
            if let Some(song) = self.queue.get(self.at).cloned() {
                self.left_lyrics(&song);
            }
        }
        if self.left_panel_pending {
            self.left_panel_pending = false;
            self.load_panel();
        }
    }

    fn queue_places(&mut self) -> Vec<usize> {
        let (mut places, playing) = if self.shuffling() && self.queue.len() > 1 {
            self.shuffle.sync(self.queue.len(), self.at);
            (self.shuffle.order.clone(), self.shuffle.position)
        } else {
            ((0..self.queue.len()).collect::<Vec<_>>(), self.at)
        };
        let first = playing.min(places.len());
        places.rotate_left(first);
        if self.shuffling() {
            up_next::show(&mut places, up_next::range(self.at, self.play_next_count));
        }
        places
    }

    fn prefetch_queue_covers(&mut self) {
        if !self.queue_covers_pending || self.queue.is_empty() {
            return;
        }
        self.queue_covers_pending = false;
        let places = self.queue_places();
        let soon: Vec<Song> = places
            .iter()
            .skip(1)
            .take(2)
            .map(|&i| &self.queue[i])
            .chain(places.last().filter(|_| places.len() > 3).map(|&i| &self.queue[i]))
            .chain(places.first().map(|&i| &self.queue[i]))
            .cloned()
            .collect();
        crate::covers::prefetch(self.http(), &soon);
    }

    fn from_list<T>(&self, source: &Source, select: impl FnOnce(&mut dyn Iterator<Item = &Song>) -> T) -> T {
        self.shared.read(|s| {
            let songs = match source {
                Source::Daily => &self.daily,
                Source::Playlist => &s.opened_songs,
                Source::Search => &self.results,
                Source::Local => &s.local,
                Source::LocalResults => &self.local_results,
                Source::History => return select(&mut s.history.iter().map(|played| &played.song)),
                Source::Album => &s.album_songs,
                Source::Top => &s.top_songs,
                Source::Artist => &s.artist_songs,
                Source::UserTop => &s.user_top_songs,
                Source::Queue => &self.queue,
            };
            select(&mut songs.iter())
        })
    }

    fn list_of(&self, source: &Source) -> Vec<Song> {
        self.from_list(source, |songs| songs.cloned().collect())
    }

    fn play_from(&mut self, source: Source, index: usize) {
        self.ensure_source(&source);
        let list = self.list_of(&source);
        if index < list.len() {
            self.failures = 0;
            self.queue_list = if source == Source::Playlist {
                self.shared.read(|s| s.opened.as_ref().map_or(0, |list| list.id))
            } else {
                0
            };
            self.set_queue(list, index);
            self.start(index);
            if self.in_heart_mode() {
                // The heart mode goes on from the new song.
                self.before_heart = None;
                self.enter_heart();
            }
        }
    }

    fn shuffle_source(&mut self, source: Source) {
        self.ensure_source(&source);
        let list = self.list_of(&source);
        if !list.is_empty() {
            self.failures = 0;
            self.queue_list = if source == Source::Playlist {
                self.shared.read(|s| s.opened.as_ref().map_or(0, |list| list.id))
            } else {
                0
            };
            self.shared.update(|s| {
                s.mode = PlayMode::Shuffle;
                save_settings(s);
            });
            self.before_heart = None;
            self.heart_pending = None;
            self.heart_filled = false;
            let first = rand::thread_rng().gen_range(0..list.len());
            self.set_queue(list, first);
            self.start(first);
        }
    }

    fn play_filtered(&mut self, source: Source, keyword: String, shuffle: bool) {
        let fq = enji_kit::search::FilterQuery::parse(&keyword);
        if fq.is_empty() {
            if shuffle {
                self.shuffle_source(source);
            } else {
                self.play_from(source, 0);
            }
            return;
        }
        self.ensure_source(&source);
        let list = self.list_of(&source);
        let filtered: Vec<Song> = if source == Source::Local {
            let folders = self.shared.read(|s| s.folders.clone());
            crate::filter_local_songs(&list, &folders, &fq)
        } else {
            list.into_iter()
                .filter(|song| fq.matches_song(song, &[]))
                .collect()
        };
        if filtered.is_empty() {
            return;
        }
        let list = renumbered(filtered);
        self.failures = 0;
        // Detach from any open playlist streaming loader so background batches
        // cannot append unfiltered tracks into the filtered subset queue.
        self.queue_list = 0;
        if shuffle {
            self.shared.update(|s| {
                s.mode = PlayMode::Shuffle;
                save_settings(s);
            });
            self.before_heart = None;
            self.heart_pending = None;
            self.heart_filled = false;
            let first = rand::thread_rng().gen_range(0..list.len());
            self.set_queue(list, first);
            self.start(first);
        } else {
            self.set_queue(list, 0);
            self.start(0);
            if self.in_heart_mode() {
                // The heart mode goes on from the new song.
                self.before_heart = None;
                self.enter_heart();
            }
        }
    }

    fn song_at(&self, source: &Source, index: usize) -> Option<Song> {
        self.from_list(source, |songs| songs.nth(index).cloned())
    }

    /// A new queue, `at` playing; Misuzu Music's `setQueue`.
    fn set_queue(&mut self, songs: Vec<Song>, at: usize) {
        self.shared.update(|s| s.fm = false);
        self.fm_waiting = false;
        self.queue = songs;
        self.play_next_count = 0;
        self.shuffle.clear();
        self.at = at.min(self.queue.len().saturating_sub(1));
        if self.shuffling() && self.queue.len() > 1 {
            self.shuffle.generate(self.queue.len(), self.at);
        }
        self.publish_queue();
    }

    fn shuffling(&self) -> bool {
        self.shared.read(|s| s.mode == PlayMode::Shuffle)
    }

    fn queue_edited(&mut self) {
        self.resume.update(&self.queue, self.at, self.position, self.play_next_count);
        self.publish_queue();
    }

    /// The queue as it plays from the playing song on, round to the songs
    /// before it: in shuffled order while shuffling. Each song keeps its
    /// place in the queue as `index`.
    fn publish_queue(&mut self) {
        self.queue = renumbered(std::mem::take(&mut self.queue));
        let places = self.queue_places();
        if self.left_at.is_none() {
            // Prefetch the first two upcoming covers, the preceding cover and the current one.
            let soon: Vec<Song> = places
                .iter()
                .skip(1)
                .take(2)
                .map(|&i| &self.queue[i])
                .chain(places.last().filter(|_| places.len() > 3).map(|&i| &self.queue[i]))
                .chain(places.first().map(|&i| &self.queue[i]))
                .cloned()
                .collect();
            crate::covers::prefetch(self.http(), &soon);
            self.queue_covers_pending = false;
        } else {
            self.queue_covers_pending = !places.is_empty();
        }
        let shown = places.iter().map(|&i| self.queue[i].clone()).collect();
        let at = self.at as i64;
        let play_next_count = self.play_next_count as i64;
        self.shared.update(|s| {
            s.queue = shown;
            s.queue_at = at;
            s.play_next_count = play_next_count;
        });
        self.tell_queue();
        self.report_to_room(false);
    }

    /// Add automatic whole-device / home-directory scan roots (without
    /// duplicating existing entries) and trigger a scan.
    fn auto_scan_local(&mut self) {
        let roots = local::auto_scan_roots();
        if roots.is_empty() {
            return self.shared.fail("未找到可扫描的本机目录");
        }
        let mut added = false;
        for root in roots {
            if !self.library.folders.iter().any(|folder| folder.url == root.url) {
                self.library.folders.push(root);
                added = true;
            }
        }
        if added {
            self.library.save();
            self.publish_library();
        }
        self.rescan();
    }

    /// Wait until any active local-file reader thread holding `url` has exited
    /// and closed its OS file handle (required on Windows before `remove_file`).
    fn release_local_reader(&mut self, url: &str) {
        if self.local_reader.as_ref().is_some_and(|reader| reader.url == url)
            && let Some(reader) = self.local_reader.take()
        {
            reader.stream.cancel();
            let (lock, cvar) = &*reader.done;
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            let _ = cvar.wait_timeout_while(guard, Duration::from_secs(2), |done| !*done);
        }
    }

    /// Remove entries from `self.queue` that do not satisfy `playable`,
    /// preserving `self.at` and `self.play_next_count`.
    fn remove_unplayable_from_queue(&mut self, playable: impl Fn(&Song) -> bool) -> bool {
        let mut changed = false;
        let mut i = 0;
        while i < self.queue.len() {
            if playable(&self.queue[i]) {
                i += 1;
                continue;
            }
            changed = true;
            self.queue.remove(i);
            if up_next::range(self.at, self.play_next_count).contains(&i) {
                self.play_next_count = self.play_next_count.saturating_sub(1);
            }
            if i < self.at {
                self.at = self.at.saturating_sub(1);
            }
        }
        if self.queue.is_empty() {
            self.at = 0;
            self.play_next_count = 0;
            self.shuffle.clear();
        } else {
            self.at = self.at.min(self.queue.len() - 1);
            let max_next = self.queue.len().saturating_sub(self.at + 1);
            self.play_next_count = self.play_next_count.min(max_next);
        }
        changed
    }

    /// Clear playback completely when no playable track remains in the queue.
    fn clear_playback(&mut self) {
        self.at = 0;
        self.play_next_count = 0;
        self.shuffle.clear();
        self.position = 0.0;
        self.left_at = None;
        self.left_lyrics_pending = false;
        self.left_panel_pending = false;
        self.queue_covers_pending = false;
        self.start_at = None;
        self.paused = false;
        self.lines.clear();
        self.resume.update(&[], 0, 0.0, 0);
        self.shared.update(|s| {
            s.current = None;
            s.current_id = 0;
            s.current_liked = false;
            s.playing = false;
            s.buffering = false;
            s.preview = false;
            s.total = "0:00".into();
            s.format.clear();
            s.lyrics.clear();
            s.lyrics_near.clear();
            s.has_lyrics = false;
            s.line = 0;
            s.scroll_to = 0;
            s.scroll_tick += 1;
            s.browsing = false;
            downloads_changed(s);
            sung(s);
        });
        self.sync_opened_current();
        self.shared.live(|live| {
            live.progress = 0.0;
            live.elapsed = "0:00".into();
            live.lit = -1.0;
        });
        self.publish_queue();
        self.tell_lyrics();
        self.show_now_playing(None);
        self.desktop_lyrics();
        self.speaker_lyrics();
        self.tell_playback();
    }

    /// Delete the Enji-downloaded local file awaiting confirmation, releasing
    /// any active playback file handle first and synchronizing all lists.
    fn delete_download(&mut self) {
        let (url, title) = self.shared.read(|s| {
            if s.delete_download_open {
                (s.delete_download_url.clone(), s.delete_download_title.clone())
            } else {
                (String::new(), String::new())
            }
        });
        self.shared.update(|s| {
            s.delete_download_open = false;
            s.delete_download_url.clear();
            s.delete_download_title.clear();
        });
        if url.is_empty() {
            return;
        }
        self.ensure_downloaded();
        let raw_url = url;
        let url = store::relocate_file_url(&raw_url).unwrap_or_else(|| raw_url.clone());
        if !self.downloaded.is_managed(&url) && !self.downloaded.is_managed(&raw_url) {
            return self.shared.fail("只能删除 Enji 下载的本地文件");
        }
        let (was_current, was_playing) = self.shared.read(|s| {
            let current_hit = s.current.as_ref().is_some_and(|song| song.file == url || song.file == raw_url);
            (current_hit, s.playing || s.buffering)
        });
        let reader_hit = self
            .local_reader
            .as_ref()
            .is_some_and(|reader| reader.url == url || reader.url == raw_url);
        let saved_position = self.position;
        if was_current || reader_hit {
            self.finish_listening(false);
            self.token += 1;
            self.audio.stop_sync();
            if let Some(stream) = self.stream.take() {
                stream.cancel();
            }
            self.release_local_reader(&url);
            if raw_url != url {
                self.release_local_reader(&raw_url);
            }
            self.normalization.cancel_and_wait();
            self.paused = true;
            self.seeking = None;
            self.normalization.reset_track();
        }
        if let Err(message) = {
            self.ensure_downloaded();
            self.ensure_library(false);
            downloads::remove_download(&mut self.downloaded, &url)
        } {
            if was_current {
                self.shared.update(|s| {
                    s.playing = false;
                    s.buffering = false;
                });
                self.show_left(saved_position, false);
                self.show_now_playing(None);
                self.show_desktop_lyrics();
                self.speaker_lyrics();
                self.tell_playback();
            }
            return self.shared.fail(message);
        }
        if raw_url != url {
            self.downloaded.remove(&raw_url);
        }
        let mut track_removed = self.library.remove_track(&url);
        if raw_url != url && self.library.remove_track(&raw_url) {
            track_removed = true;
        }
        if track_removed {
            let library = self.library.clone();
            tokio::task::spawn_blocking(move || local::tidy_covers(&library));
        }
        self.publish_library();
        let netease = self.shared.read(|s| s.netease);
        let playable = |song: &Song| !song.file.is_empty() || (netease && song.id > 0);
        if was_current {
            if self.queue.get(self.at).is_some_and(playable) {
                self.lines.clear();
                self.shared.update(|s| {
                    s.playing = false;
                    s.buffering = false;
                    s.format.clear();
                    s.lyrics.clear();
                    s.lyrics_near.clear();
                    s.has_lyrics = false;
                    s.line = 0;
                    s.browsing = false;
                    sung(s);
                });
                self.show_left(0.0, true);
                self.publish_queue();
                self.tell_lyrics();
                self.show_now_playing(Some(0.0));
                self.desktop_lyrics();
                self.speaker_lyrics();
                self.tell_playback();
            } else {
                self.remove_unplayable_from_queue(playable);
                if self.queue.is_empty() {
                    self.clear_playback();
                } else if was_playing {
                    self.start(self.at);
                } else {
                    let next = self.queue[self.at].clone();
                    let liked = self.is_song_liked(&next);
                    self.lines.clear();
                    self.shared.update(|s| {
                        s.current = Some(next.clone());
                        s.current_id = next.id;
                        s.current_liked = liked;
                        s.playing = false;
                        s.buffering = false;
                        s.preview = false;
                        s.total = next.duration.clone();
                        s.format.clear();
                        s.lyrics.clear();
                        s.lyrics_near.clear();
                        s.has_lyrics = false;
                        s.line = 0;
                        s.browsing = false;
                        downloads_changed(s);
                        sung(s);
                    });
                    self.sync_opened_current();
                    self.show_left(0.0, true);
                    self.publish_queue();
                    self.tell_lyrics();
                    self.show_now_playing(Some(0.0));
                    self.desktop_lyrics();
                    self.speaker_lyrics();
                    self.tell_playback();
                }
            }
        } else {
            self.remove_unplayable_from_queue(playable);
            self.queue_edited();
        }
        self.shared.tell(format!("已删除《{title}》的本地文件"));
    }

    /// Read the local folders again, away from the worker; while a scan
    /// reads, the next one waits for it.
    fn rescan(&mut self) {
        if self.library.folders.is_empty() {
            return;
        }
        if self.scanning {
            self.scan_again = true;
            return;
        }
        self.scanning = true;
        let library = self.library.clone();
        let jobs = self.jobs.clone();
        self.shared.update(|s| s.scanning = true);
        tokio::task::spawn_blocking(move || {
            let report = |tracks, done, total| {
                let _ = jobs.send(Job::ScanRead { tracks, done, total });
            };
            let library = library.scan(now_ms(), report);
            let _ = jobs.send(Job::Scanned(library));
        });
    }

    /// The playing song as the system shows it, at `position` seconds or
    /// where it plays now; nothing when no song is on.
    fn show_now_playing(&self, position: Option<f64>) {
        if !self.now_playing_active {
            return;
        }
        let current = self.shared.read(|s| {
            s.current.clone().map(|song| {
                let liked = (s.login == Login::In && song.id > 0).then_some(s.current_liked);
                (song, s.playing, liked)
            })
        });
        let Some((song, playing, liked)) = current else {
            return bern::now_playing::update(None);
        };
        let artwork = self.now_artwork.as_ref().filter(|(token, _)| *token == self.token).map(|(_, bytes)| bytes.clone());
        bern::now_playing::update(Some(&bern::now_playing::NowPlaying {
            title: song.name,
            artist: song.artists,
            album: song.album,
            artwork,
            duration: song.seconds,
            position: position.unwrap_or(self.position),
            playing,
            liked,
        }));
    }

    /// The sung line and the next (or its translation) floating over the
    /// screen while desktop lyrics are on; the song's name before its lyrics
    /// come; nothing when they are off or no song is on.
    fn desktop_lyrics(&mut self) {
        let line = self.shared.read(|s| {
            json!({ "text": s.lyric_now, "translation": s.lyric_now_translation, "next": s.lyric_next, "index": s.line })
        });
        self.send_plugins("lyric", line);
        self.show_desktop_lyrics();
    }

    /// The desktop lyrics as they are now, with their bar: playback, the
    /// lock and closing; locked, only the lock.
    fn show_desktop_lyrics(&self) {
        use bern::overlay::{Button, Line, Overlay};
        let shown = self.shared.read(|s| {
            let song = s.current.as_ref().filter(|_| s.desktop_lyrics)?;
            let (first, second) = if s.lyric_now.is_empty() {
                (song.name.clone(), song.artists.clone())
            } else if s.show_translation && !s.lyric_now_translation.is_empty() {
                (s.lyric_now.clone(), s.lyric_now_translation.clone())
            } else {
                (s.lyric_now.clone(), s.lyric_next.clone())
            };
            let (lit, clock, since) = enji_kit::live::read(|live| (live.lit, live.clock, live.since));
            let route = (lit >= 0.0 && !s.lyric_now.is_empty())
                .then(|| bern::overlay::Route::new(&s.lyric_now_path, clock, since));
            let first_ruby = if s.show_furigana && !s.lyric_now.is_empty() { s.lyric_now_ruby.clone() } else { String::new() };
            let second_ruby = if s.show_furigana && !s.lyric_now.is_empty()
                && !(s.show_translation && !s.lyric_now_translation.is_empty()) {
                s.lyric_next_ruby.clone()
            } else { String::new() };
            let font_family = fonts::effective_lyric_font(&s.lyric_font, &s.ui_font);
            Some((first, second, first_ruby, second_ruby, route, s.desktop_lyrics_locked, s.playing, s.desktop_style.clone(), s.desktop_style_supported, font_family))
        });
        let Some((first, second, first_ruby, second_ruby, route, locked, playing, mut style, adjustable, font_family)) = shown else {
            return bern::overlay::hide(desktop_style::OVERLAY_ID);
        };
        if let Some(rgb) = self.plugin_desktop_color(true) {
            style.primary_rgb = rgb;
        }
        if let Some(rgb) = self.plugin_desktop_color(false) {
            style.secondary_rgb = rgb;
        }
        let button = |id: &str, symbol: &str| Button { id: id.into(), symbol: symbol.into(), while_locked: false };
        let mut buttons = vec![
            button("previous", "backward.fill"),
            button("toggle", if playing { "pause.fill" } else { "play.fill" }),
            button("next", "forward.fill"),
        ];
        if adjustable {
            buttons.push(button("style", "gearshape"));
        }
        buttons.push(Button { id: "lock".into(), symbol: if locked { "lock.open.fill" } else { "lock.fill" }.into(), while_locked: true });
        buttons.push(button("close", "xmark"));
        bern::overlay::show_styled(
            desktop_style::OVERLAY_ID,
            &Overlay {
                lines: vec![
                    Line { text: first, ruby: first_ruby, size: style.primary_size, bold: true, color: desktop_style::color(&style, true), lit: None, route },
                    Line { text: second, ruby: second_ruby, size: style.secondary_size, bold: false, color: desktop_style::color(&style, false), lit: None, route: None },
                ],
                place: bern::overlay::Place::Free,
                locked,
                buttons,
            },
            desktop_style::text(&style, font_family),
        );
    }

    fn flush_desktop_style(&mut self) {
        if self.desktop_save_after.take().is_some() {
            self.shared.read(save_settings);
        }
    }

    fn edit_desktop_style(&mut self, edit: DesktopEdit) {
        if !self.shared.read(|s| s.desktop_style_supported) {
            return;
        }
        self.shared.update(|s| edit.apply(&mut s.desktop_style));
        self.desktop_save_after = Some(Instant::now() + Duration::from_millis(400));
        self.show_desktop_lyrics();
    }

    fn enter_mini_window(&mut self) {
        if !self.shared.read(|s| s.mini_window_supported) {
            return;
        }
        self.ensure_left_lyrics();
        self.mini_opening_until = Some(Instant::now() + MINI_OPEN_GRACE);
        self.shared.update(|s| {
            s.mini_window = true;
        });
        self.clear_transient_notices();
        bern::window::open(MINI_WINDOW_ID);
        bern::window::close(MAIN_WINDOW_ID);
    }

    fn set_mini_window(&mut self, shown: bool) {
        if !self.shared.read(|s| s.mini_window_supported) {
            return;
        }
        if shown {
            self.ensure_left_lyrics();
            self.mini_opening_until = Some(Instant::now() + MINI_OPEN_GRACE);
            self.shared.update(|s| {
                s.mini_window = true;
            });
            bern::window::open(MINI_WINDOW_ID);
        } else {
            self.mini_opening_until = None;
            bern::window::close(MINI_WINDOW_ID);
            self.shared.update(|s| {
                s.mini_window = false;
                s.mini_volume_open = false;
                s.mini_playlist_open = false;
            });
        }
    }

    fn toggle_mini_window(&mut self) {
        if !self.shared.read(|s| s.mini_window_supported) {
            return;
        }
        let open = bern::window::is_open(MINI_WINDOW_ID) || self.shared.read(|s| s.mini_window);
        if open {
            self.restore_from_mini();
        } else {
            self.enter_mini_window();
        }
    }

    fn restore_from_mini(&mut self) {
        self.mini_opening_until = None;
        bern::window::open(MAIN_WINDOW_ID);
        bern::window::close(MINI_WINDOW_ID);
        self.shared.update(|s| {
            s.mini_window = false;
            s.mini_volume_open = false;
            s.mini_playlist_open = false;
        });
    }

    fn close_mini_window(&mut self) {
        self.mini_opening_until = None;
        bern::window::close(MINI_WINDOW_ID);
        self.shared.update(|s| {
            s.mini_window = false;
            s.mini_volume_open = false;
            s.mini_playlist_open = false;
        });
    }

    fn sync_mini_window_open(&mut self) {
        if !self.shared.read(|s| s.mini_window_supported) {
            return;
        }
        let open_now = bern::window::is_open(MINI_WINDOW_ID);
        if open_now {
            self.mini_opening_until = None;
            if !self.shared.read(|s| s.mini_window) {
                self.shared.update(|s| {
                    s.mini_window = true;
                });
            }
            return;
        }
        if self.mini_opening_until.is_some_and(|until| Instant::now() < until) {
            return;
        }
        self.mini_opening_until = None;
        if self.shared.read(|s| s.mini_window) {
            self.shared.update(|s| {
                s.mini_window = false;
                s.mini_volume_open = false;
                s.mini_playlist_open = false;
            });
        }
    }

    fn clear_transient_notices(&mut self) {
        self.active_toast = None;
        self.shared.clear_toast(None);
    }

    fn sync_transient_notices(&mut self) {
        self.sync_transient_notices_at(Instant::now(), bern::window::is_open(MAIN_WINDOW_ID));
    }

    fn sync_transient_notices_at(&mut self, now: Instant, main_open: bool) {
        let main_just_closed = self.main_window_open && !main_open;
        self.main_window_open = main_open;
        if main_just_closed {
            self.clear_transient_notices();
            return;
        }
        match self.shared.read(active_toast) {
            None => {
                self.active_toast = None;
            }
            Some(token) => match self.active_toast {
                Some((tracked, deadline)) if tracked == token => {
                    if now >= deadline {
                        self.active_toast = None;
                        self.shared.clear_toast(Some(token));
                    }
                }
                _ => {
                    self.active_toast = Some((token, now + TOAST_TTL));
                }
            },
        }
    }

    /// The sung line, or the song's name before singing starts, on a
    /// connected speaker screen while speaker lyrics are on and the song
    /// plays.
    fn speaker_lyrics(&mut self) {
        let active = self.shared.read(|s| {
            let on = s.speaker_lyrics
                && (s.playing || s.buffering)
                && !self.paused
                && self.left_at.is_none();
            let song = s.current.as_ref().filter(|_| on)?;
            Some((song.name.clone(), s.has_lyrics, s.lyric_now.clone()))
        });
        let next = active.and_then(|(name, has_lyrics, lyric_now)| {
            let shown = if self.lines.is_empty() && has_lyrics && !lyric_now.trim().is_empty() {
                crate::k20::screen_line(
                    &name,
                    &[lyrics::Line {
                        time: 0.0,
                        text: lyric_now,
                        translation: None,
                        ruby: Vec::new(),
                        words: Vec::new(),
                    }],
                    self.position,
                )
            } else {
                crate::k20::screen_line(&name, &self.lines, self.position)
            };
            shown.map(|line| (self.token, line))
        });
        if self.speaker_shown == next {
            return;
        }
        self.speaker_shown = next.clone();
        crate::k20::show(self.token, next.as_ref().map(|(_, line)| line.as_str()));
    }

    /// Start the enabled plugins, show them, and tell them what plays.
    fn start_plugins(&mut self) {
        // Old releases did not grant playback or gain control. Neither an app upgrade nor
        // replacing an installed package while Enji was closed constitutes user consent.
        let saved = store::settings();
        let installed = plugins::installed();
        self.enabled_plugins.retain(|id| installed.iter().find(|(p, _)| &p.id == id).is_some_and(|(p, _)| {
            plugin_api::writes_granted(p, |permission| saved["plugin_writes"][id.as_str()][permission].as_bool() == Some(true))
        }));
        let (plugins, errors) = plugins::Plugins::start(&self.enabled_plugins);
        self.plugins = plugins;
        for message in errors {
            self.shared.fail(message);
        }
        self.publish_plugins();
        self.sync_av3a_plugin(false);
        self.greet_plugins();
    }

    /// Synchronize AV3A decoder activation with the `enji.av3a` plugin state.
    fn sync_av3a_plugin(&mut self, notify_download: bool) {
        let enabled = self.plugins.is_running(audio::av3a::PLUGIN_ID);
        audio::av3a::set_enabled(enabled);
        if !enabled {
            return;
        }
        if avs3a::runtime_assets_ready() {
            audio::av3a::set_last_error(None);
            return;
        }
        let dir = audio::av3a::assets_dir();
        if audio::av3a::assets_present_on_disk(&dir) && audio::av3a::load_assets_from_dir(&dir).is_ok() {
            return;
        }
        self.fetch_av3a_assets(notify_download);
    }

    fn fetch_av3a_assets(&mut self, notify: bool) {
        if avs3a::runtime_assets_ready() {
            return;
        }
        let dir = audio::av3a::assets_dir();
        if audio::av3a::assets_present_on_disk(&dir) && audio::av3a::load_assets_from_dir(&dir).is_ok() {
            return;
        }
        if audio::av3a::is_downloading() {
            return;
        }
        audio::av3a::set_downloading(true);
        audio::av3a::set_last_error(None);
        if notify {
            self.shared.tell("正在联网下载臻音全景声解码数据…");
        }
        let http = self.http().clone();
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let result = audio::av3a::ensure_assets(&http, dir).await;
            let _ = jobs.send(Job::Av3aAssetsReady(result));
        });
    }

    /// The installed plugins, and the market's with what is installed and
    /// newer.
    fn publish_plugins(&mut self) {
        let installed = plugins::installed();
        self.normalization.scopes.clear();
        let shown: Vec<Plugin> = installed.iter().map(|(pack, _)| {
            let enabled = self.plugins.is_running(&pack.id);
            let values = plugins::setting_values(pack);
            if enabled && pack.has("audio_gain") {
                // A changed setting or upgraded policy must not reuse a stale suggestion.
                let scope = normalization::digest(json!([pack.id, pack.version, values]).to_string().as_bytes());
                self.normalization.scopes.insert(pack.id.clone(), scope);
            }
            plugin_api::installed_row(pack, enabled, &values)
        }).collect();
        // The last meter subscriber may just have been disabled: the quick tick then stops.
        audio::follow_beat(self.plugins.wants_audio());
        let offers: Vec<Offer> = self
            .listings
            .iter()
            .map(|listing| {
                let have = installed.iter().find(|(pack, _)| pack.id == listing.pack.id);
                Offer {
                    id: listing.pack.id.clone(),
                    name: listing.pack.name.clone(),
                    version: listing.pack.version.clone(),
                    description: listing.pack.description.clone(),
                    author: listing.pack.author.clone(),
                    audio_gain: listing.pack.has("audio_gain"),
                    playback_control: listing.pack.has("playback_control"),
                    installed: have.is_some(),
                    newer: have.is_some_and(|(pack, _)| plugins::is_newer(&listing.pack.version, &pack.version)),
                    fits: listing.pack.fits_here(),
                    platforms: listing.pack.platforms_label(),
                }
            })
            .collect();
        self.shared.update(|s| {
            s.has_plugins = !shown.is_empty();
            s.has_gain_plugins = shown.iter().any(|p| p.enabled && p.audio_gain);
            s.has_player_actions = shown.iter().any(|p| p.enabled && !p.player_actions.is_empty());
            s.has_track_actions = shown.iter().any(|p| p.enabled && !p.track_actions.is_empty());
            if !shown.iter().any(|p| p.enabled && p.audio_gain && p.id == s.loudness_provider) {
                s.loudness_provider.clear();
            }
            if !(if s.plugin_action_player { s.has_player_actions } else { s.has_track_actions }) {
                s.plugin_action_song = None;
            }
            s.plugins = shown;
            s.has_offers = !offers.is_empty();
            s.offers = offers;
        });
    }

    /// What the plugins may read with each event.
    fn plugin_snapshot(&self) -> Value {
        self.shared.read(|s| {
            json!({
                "playing": s.playing, "position": self.position,
                "duration": s.current.as_ref().map_or(0.0, |song| song.seconds),
                "mode": plugin_api::mode_name(&s.mode),
                "desktopLyrics": s.desktop_lyrics && s.current.is_some(),
                "taskbarTheme": if self.taskbar_light { "light" } else { "dark" },
                "playbackToken": s.current.as_ref().map(|_| self.token.to_string()),
                "song": s.current.as_ref().map(plugin_api::public_song),
                "loudness": self.normalization.snapshot(self.token, s.loudness_enabled, &s.loudness_provider),
            })
        })
    }

    fn send_plugins(&mut self, event: &str, data: Value) {
        if self.plugins.is_empty() {
            return;
        }
        let snapshot = self.plugin_snapshot();
        self.plugins.send(event, &data, &snapshot);
    }

    /// The song that plays and its sung line, for plugins that just
    /// started or a song that just began.
    fn greet_plugins(&mut self) {
        if self.plugins.is_empty() {
            return;
        }
        let song = self.plugin_snapshot()["song"].clone();
        if !song.is_null() {
            self.send_plugins("song", song);
        }
        let line = self.shared.read(|s| {
            json!({ "text": s.lyric_now, "translation": s.lyric_now_translation, "next": s.lyric_next, "index": s.line })
        });
        self.send_plugins("lyric", line);
        self.tell_playback();
        self.tell_loudness();
    }

    fn plugin_desktop_color(&self, primary: bool) -> Option<i64> {
        self.desktop_lyric_colors.iter().rev().find_map(|(_, p, s)| if primary { *p } else { *s })
    }

    fn set_plugin_desktop_color(&mut self, plugin: &str, primary: Option<i64>, secondary: Option<i64>) {
        let before = (self.plugin_desktop_color(true), self.plugin_desktop_color(false));
        self.desktop_lyric_colors.retain(|(id, _, _)| id != plugin);
        if primary.is_some() || secondary.is_some() {
            self.desktop_lyric_colors.push((plugin.to_owned(), primary, secondary));
        }
        let after = (self.plugin_desktop_color(true), self.plugin_desktop_color(false));
        if before != after {
            self.show_desktop_lyrics();
        }
    }

    /// The music's loudness for the plugins that hear it, and what the
    /// plugins asked for.
    fn plugin_tick(&mut self) {
        if !self.plugins.is_empty() && self.taskbar_theme_checked.elapsed() >= Duration::from_millis(500) {
            self.taskbar_theme_checked = Instant::now();
            let light = bern::overlay::taskbar_light();
            if light != self.taskbar_light {
                self.taskbar_light = light;
                let theme = if light { "light" } else { "dark" };
                self.send_plugins("taskbarTheme", json!({ "theme": theme, "light": light }));
            }
        }
        let (playing, desktop_visible) = self.shared.read(|s| (s.playing, s.desktop_lyrics && s.current.is_some()));
        let hearing = self.plugins.wants_audio();
        audio::follow_beat(hearing);
        if playing && hearing {
            // Only a beat told since the last time; two would not be seen apart.
            let (told, beat) = audio::beat();
            let strength = if told != self.beats_told { beat.strength } else { 0.0 };
            self.beats_told = told;
            // A beat goes at once. Between beats the loudness goes less
            // often: each event crosses over to the plugin on the UI thread.
            if strength > 0.0 || self.plugins_heard.elapsed() >= HEARD_EVERY {
                self.plugins_heard = Instant::now();
                let (level, bass) = audio::levels();
                let position = self.position;
                self.send_plugins("audio", json!({ "level": level, "bass": bass, "beat": strength, "bpm": beat.bpm, "position": position }));
            }
        }
        if self.plugins.wants_frames() && (desktop_visible || !self.plugin_overlays.is_empty()) {
            let elapsed = self.plugins_framed.elapsed();
            if elapsed >= FRAME_EVERY {
                self.plugins_framed = Instant::now();
                let dt = elapsed.as_secs_f64().min(0.1);
                let time = self.plugins_started.elapsed().as_secs_f64();
                self.plugins.send_frame(&json!({
                    "time": time,
                    "dt": dt,
                    "playing": playing,
                    "desktopLyrics": desktop_visible,
                }));
            }
        }
        for (plugin, call) in self.plugins.calls() {
            match call {
                plugins::Call::OverlayShow(id, spec) => {
                    let id = plugins::overlay_id(&plugin, &id);
                    bern::overlay::show_styled(&id, &plugins::overlay(&spec), plugins::overlay_style(&spec));
                    self.plugin_overlays.insert(id);
                }
                plugins::Call::OverlayHide(id) => {
                    let id = plugins::overlay_id(&plugin, &id);
                    bern::overlay::hide(&id);
                    self.plugin_overlays.remove(&id);
                }
                plugins::Call::DesktopLyricColor { primary, secondary } => {
                    self.set_plugin_desktop_color(&plugin, primary, secondary);
                }
                plugins::Call::WantFrames(_) => {}
                plugins::Call::CoverPulse(strength) => self.shared.live(|live| {
                    if strength < 0.34 {
                        live.pulse_soft += 1;
                    } else if strength < 0.67 {
                        live.pulse += 1;
                    } else {
                        live.pulse_strong += 1;
                    }
                }),
                plugins::Call::Toast(message) => self.shared.tell(message),
                plugins::Call::Log(message) => eprintln!("plugin {plugin}: {message}"),
                plugins::Call::QueuePage { request_id, offset, limit } => self.plugin_queue_page(&plugin, &request_id, offset, limit),
                plugins::Call::LyricsTimeline { request_id, playback_token, offset, limit } => {
                    self.plugin_lyrics_page(&plugin, &request_id, &playback_token, offset, limit);
                }
                plugins::Call::PlaybackControl { operation, playback_token, seconds } => self.plugin_control(&operation, &playback_token, seconds),
                plugins::Call::SuggestTrackGain { source_key, gain_db } => {
                    if self.shared.read(|s| s.loudness_enabled && s.loudness_provider == plugin) {
                        self.normalization.suggest(&plugin, &source_key, gain_db);
                    }
                }
                plugins::Call::StorageSet(..) => {}
            }
        }
    }

    /// Take down the overlays and transient desktop lyric color overrides a plugin put up.
    fn hide_plugin_overlays(&mut self, plugin: &str) {
        let prefix = plugins::overlay_id(plugin, "");
        let mine: Vec<String> = self.plugin_overlays.iter().filter(|id| id.starts_with(&prefix)).cloned().collect();
        for id in mine {
            bern::overlay::hide(&id);
            self.plugin_overlays.remove(&id);
        }
        self.set_plugin_desktop_color(plugin, None, None);
    }

    /// Read or download `song`'s cover for the system's now playing.
    fn fetch_now_artwork(&mut self, song: &Song) {
        self.now_artwork = None;
        let (url, jobs, token) = (song.artwork.url.clone(), self.jobs.clone(), self.token);
        if url.starts_with("file:") {
            if let Some(path) = bern::files::file_path(&url) {
                tokio::task::spawn_blocking(move || {
                    if let Ok(bytes) = std::fs::read(path) {
                        let _ = jobs.send(Job::NowArtwork { token, bytes: Arc::new(bytes) });
                    }
                });
            }
        } else if url.starts_with("http") {
            let http = self.http().clone();
            tokio::spawn(async move {
                if let Ok(response) = http.get(&url).send().await.and_then(|r| r.error_for_status())
                    && let Ok(bytes) = response.bytes().await
                {
                    let _ = jobs.send(Job::NowArtwork { token, bytes: Arc::new(bytes.to_vec()) });
                }
            });
        }
    }

    /// The downloaded files of `tracks` known as their NetEase songs, without
    /// searching.
    fn downloaded_origins(&self, tracks: &mut [local::Track]) {
        self.downloaded.apply_origins(tracks);
    }

    /// Remove a cached local/downloaded track whose backing file no longer exists
    /// on disk, keeping tracks on unmounted external folders intact.
    fn prune_missing_local(&mut self, missing_url: &str) -> bool {
        self.ensure_downloaded();
        self.ensure_library(false);
        let tracked_download = self.downloaded.is_managed(missing_url);
        let folder_available = self
            .library
            .tracks
            .iter()
            .find(|track| track.url == missing_url)
            .and_then(|track| bern::files::file_path(&track.folder))
            .is_some_and(|dir| dir.is_dir());
        let mut changed = false;
        if tracked_download && self.downloaded.remove(missing_url) {
            changed = true;
        }
        if (tracked_download || folder_available) && self.library.remove_track(missing_url) {
            changed = true;
            let library = self.library.clone();
            tokio::task::spawn_blocking(move || local::tidy_covers(&library));
        }
        if changed {
            self.publish_library();
        }
        changed
    }

    /// Download `song` from NetEase, unless it is not a NetEase song, a copy
    /// is here already, or it is downloading.
    fn download(&mut self, mut song: Song) {
        if song.id <= 0 {
            return self.shared.fail(format!("《{}》是本地歌曲，不用下载", song.name));
        }
        if !song.file.is_empty() {
            if bern::files::file_path(&song.file).is_some_and(|path| !path.exists()) {
                let missing_url = song.file.clone();
                self.prune_missing_local(&missing_url);
                song.file.clear();
                song.downloaded = false;
            } else {
                return self.shared.tell(format!("《{}》已在本地", song.name));
            }
        }
        let (netease, quality, busy) =
            self.shared.read(|s| (s.netease, s.quality.clone(), s.downloads.iter().any(|download| download.id == song.id)));
        if !netease {
            return self.shared.fail("网易云音乐已在设置中关闭");
        }
        if matches!(quality, Quality::Vivid) && !audio::av3a::is_ready() {
            return self.shared.fail(audio::av3a::unavailable_reason());
        }
        if busy {
            return self.shared.tell(format!("《{}》正在下载", song.name));
        }
        self.shared.update(|s| {
            s.downloads.push(Download { id: song.id, name: song.name.clone(), artists: song.artists.clone(), progress: 0.0 });
            downloads_changed(s);
        });
        self.shared.tell(format!("开始下载《{}》", song.name));
        let (client, http, jobs) = (enji_kit::client(), self.http().clone(), self.jobs.clone());
        tokio::spawn(async move {
            let id = song.id;
            // Reported each percent, not each chunk.
            let shown = std::sync::atomic::AtomicI64::new(-1);
            let progress = |part: f64| {
                let percent = (part * 100.0) as i64;
                if shown.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent {
                    let _ = jobs.send(Job::DownloadProgress { id, progress: part.clamp(0.0, 1.0) });
                }
            };
            let job = match downloads::fetch(&client, &http, &song, level(quality), progress).await {
                Ok(path) => Job::Downloaded { song, path },
                Err(message) => Job::DownloadFailed { id, message },
            };
            let _ = jobs.send(job);
        });
    }

    /// The library as the interface shows it: the newest songs first.
    fn publish_library(&mut self) {
        self.ensure_downloaded();
        let mut songs = local::library_songs(&self.library.tracks, &self.downloaded);
        enji_kit::copies::set_copies(&songs);
        if self.local_playlists.sync_with_library(&songs) {
            self.publish_local_playlists();
            if let Some(id) = self
                .shared
                .read(|s| s.opened.as_ref().map(|list| list.id))
                .filter(|&id| crate::playlists::is_local(id))
            {
                self.refresh_opened_local_playlist(id);
            }
            self.sync_current_liked();
        }
        self.redress();
        let seconds: f64 = songs.iter().map(|song| song.seconds).sum();
        let minutes = (seconds / 60.0).round() as i64;
        let folders = build_library_folders(&self.library);
        self.shared.update(|s| {
            s.has_local = !songs.is_empty();
            s.local_count = songs.len() as i64;
            s.local_hours = minutes / 60;
            s.local_minutes = minutes % 60;
            arrange(&mut songs, &s.order, s.order_reversed);
            songs.shrink_to_fit();
            s.local = songs;
            s.has_folders = !folders.is_empty();
            s.folders = folders;
        });
    }

    /// The songs from NetEase in the lists and the queue played from their
    /// local copies, where there are; stale files removed from the library
    /// are cleared everywhere.
    fn redress(&mut self) {
        enji_kit::dress_all(&mut self.queue);
        enji_kit::dress_all(&mut self.top_all);
        enji_kit::dress_all(&mut self.top_week);
        enji_kit::dress_all(&mut self.daily);
        enji_kit::dress_all(&mut self.results);
        if let Some((before, _)) = &mut self.before_heart {
            enji_kit::dress_all(before);
        }
        self.local_results.retain(|song| !song.file.is_empty() && enji_kit::copies::has_file(&song.file));
        if self.history_loaded {
            let mut history_changed = false;
            for entry in &mut self.history {
                let before = (entry.song.file.clone(), entry.song.downloaded);
                enji_kit::copies::dress(&mut entry.song);
                if entry.song.file != before.0 || entry.song.downloaded != before.1 {
                    history_changed = true;
                }
            }
            if history_changed {
                self.save_history();
            }
        }
        self.shared.update(|s| {
            for list in [&mut s.opened_songs, &mut s.album_songs, &mut s.artist_songs, &mut s.queue, &mut s.top_songs] {
                enji_kit::dress_all(list);
            }
            for song in &mut s.user_top_songs {
                enji_kit::copies::dress(song);
            }
            // The playing song too: once it is downloaded, there is no more
            // to download; once its download is deleted, clear stale local state.
            if let Some(current) = &mut s.current {
                enji_kit::copies::dress(current);
            }
        });
    }

    /// Match the local files not tried yet with NetEase's songs, one search
    /// at a time, a little apart.
    fn match_library(&mut self) {
        let (netease, online) = self.shared.read(|s| (s.netease, s.online_info));
        if self.auto_matching || !netease || !online {
            return;
        }
        let todo: Vec<(String, String, String, f64)> = self
            .library
            .tracks
            .iter()
            .filter(|track| track.matched.is_empty())
            .map(|track| (track.url.clone(), track.title.clone(), track.artists.clone(), track.seconds))
            .collect();
        if todo.is_empty() {
            return;
        }
        self.auto_matching = true;
        let total = todo.len() as i64;
        self.shared.update(|s| {
            s.auto_matching = true;
            s.match_done = 0;
            s.match_total = total;
        });
        let (client, jobs, shared) = (enji_kit::client(), self.jobs.clone(), self.shared.clone());
        tokio::spawn(async move {
            for (url, title, artists, seconds) in todo {
                // Turning NetEase or online info off stops it before the
                // next search; turned on again, it goes on from there.
                if !shared.read(|s| s.netease && s.online_info) {
                    break;
                }
                let found = match search_songs(&client, &title, &artists, 10).await {
                    Some(found) => Some(best_match(&found, &title, &artists, seconds).map(found_of)),
                    None => None,
                };
                if jobs.send(Job::Matched { url, found }).is_err() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1200)).await;
            }
            let _ = jobs.send(Job::MatchingDone);
        });
    }

    /// Search NetEase for the local song at `index` of a list, to choose
    /// its NetEase song by hand.
    fn begin_matching(&mut self, source: Source, index: usize) {
        self.ensure_source(&source);
        self.ensure_library(false);
        let Some(song) = self.song_at(&source, index).filter(|song| !song.file.is_empty()) else { return };
        let (title, artists) = self
            .library
            .tracks
            .iter()
            .find(|track| track.url == song.file)
            .map(|track| (track.title.clone(), track.artists.clone()))
            .unwrap_or((song.name.clone(), song.artists.clone()));
        self.shared.update(|s| s.matching = Some(song));
        self.find_candidates(title, artists);
    }

    /// NetEase's songs for the words, to choose the one being matched from.
    fn find_candidates(&mut self, title: String, artists: String) {
        self.shared.update(|s| {
            s.match_candidates.clear();
            s.has_match_candidates = false;
            s.match_loading = true;
        });
        let (client, shared) = (enji_kit::client(), self.shared.clone());
        tokio::spawn(async move {
            let found = search_songs(&client, &title, &artists, 20).await.unwrap_or_default();
            let candidates = convert::songs(&Value::Array(found), &Value::Null);
            shared.update(|s| {
                s.has_match_candidates = !candidates.is_empty();
                s.match_candidates = candidates;
                s.match_loading = false;
            });
        });
    }

    /// The song being matched by hand is `found`, or no NetEase song.
    fn set_match(&mut self, found: Option<Found>, how: &str) {
        self.ensure_library(false);
        let Some(song) = self.shared.read(|s| s.matching.clone()) else { return };
        if let Some(track) = self.library.tracks.iter_mut().find(|track| track.url == song.file) {
            apply_match(track, found, how);
        }
        self.library.save();
        self.shared.update(|s| s.matching = None);
        self.publish_library();
        // The queue had the song by its old id.
        let Some(now) = self.shared.read(|s| s.local.iter().find(|one| one.file == song.file).cloned()) else { return };
        for one in self.queue.iter_mut().filter(|one| one.file == song.file) {
            *one = Song { index: one.index, rank: one.rank, ..now.clone() };
        }
        self.publish_queue();
    }

    fn load_history(&mut self) {
        let mut changed = false;
        self.history = store::history()
            .iter()
            .map(|value| {
                let mut song = convert::song_from_json(&value["song"], 0);
                if store::relocate_song(&mut song) {
                    changed = true;
                }
                Entry {
                    song,
                    at: value["at"].as_i64().unwrap_or(0),
                    plays: value["plays"].as_i64().unwrap_or(1),
                }
            })
            .filter(|entry| entry.song.id != 0)
            .collect();
        if changed {
            self.save_history();
        } else {
            self.publish_history();
        }
    }

    fn save_history(&self) {
        let kept: Vec<Value> = self
            .history
            .iter()
            .map(|entry| serde_json::json!({ "song": convert::song_json(&entry.song), "at": entry.at, "plays": entry.plays }))
            .collect();
        store::save_history(&kept);
        self.publish_history();
    }

    /// The history as it shows: with NetEase off, only the local songs.
    fn publish_history(&self) {
        let netease = self.shared.read(|s| s.netease);
        let played: Vec<Played> = self
            .history
            .iter()
            .filter(|entry| netease || !entry.song.file.is_empty())
            .enumerate()
            .map(|(i, entry)| Played {
                key: i as i64,
                song: Song { index: i as i64, rank: i as i64 + 1, ..entry.song.clone() },
                when: when(entry.at),
                plays: entry.plays,
            })
            .collect();
        self.shared.update(|s| {
            s.has_history = !played.is_empty();
            s.history = played;
        });
    }

    /// `song` played now: first in the history, once more.
    fn record(&mut self, song: Song) {
        self.ensure_history();
        let plays = match self.history.iter().position(|entry| entry.song.id == song.id) {
            Some(place) => self.history.remove(place).plays + 1,
            None => 1,
        };
        self.history.insert(0, Entry { song, at: now_ms(), plays });
        self.history.truncate(HISTORY);
        self.save_history();
    }

    /// Every list shows the play counts as they are now.
    fn show_counts(&mut self) {
        crate::plays::dress(&mut self.queue);
        self.shared.update(|s| {
            for list in [
                &mut s.opened_songs,
                &mut s.album_songs,
                &mut s.artist_songs,
                &mut s.queue,
                &mut s.local,
            ] {
                crate::plays::dress(list);
            }
            for played in &mut s.history {
                crate::plays::dress(std::slice::from_mut(&mut played.song));
            }
        });
    }

    /// NetEase's all-time counts of the account's most played songs.
    fn load_plays(&self) {
        let (client, jobs, uid) = (enji_kit::client(), self.jobs.clone(), self.uid);
        if uid <= 0 {
            return;
        }
        tokio::spawn(async move {
            let Ok(r) = client.user_record(&enji_kit::query().param("uid", &param(uid)).param("type", "0")).await else {
                return;
            };
            let found: std::collections::HashMap<i64, i64> = r.body["allData"]
                .as_array()
                .map(|all| {
                    all.iter()
                        .filter_map(|one| Some((one["song"]["id"].as_i64()?, one["playCount"].as_i64()?)))
                        .collect()
                })
                .unwrap_or_default();
            crate::plays::set_netease(found);
            let _ = jobs.send(Job::Counted);
        });
    }

    // MARK: Albums and singers

    fn configured_default_playlist(&self) -> Option<i64> {
        let (netease, signed_in, id) =
            self.shared.read(|s| (s.netease, s.login == Login::In, s.default_playlist));
        if crate::playlists::is_local(id) {
            self.local_playlists.exists(id).then_some(id)
        } else if id > 0 && netease && signed_in {
            Some(id)
        } else {
            None
        }
    }

    fn base_matches_default_library(&self, id: i64) -> bool {
        self.base_is_default_library
            && self.details.base.len() == 1
            && self.details.base.first() == Some(&(Detail::Playlist, id))
    }

    fn ensure_background_default_library(&mut self) {
        if !self.on_library_page
            && !self.details.overlay_active
            && self.details.base.is_empty()
            && let Some(id) = self.configured_default_playlist()
        {
            self.open_default_library(id);
        }
    }

    /// Atomically replace the base detail with the Library page's default
    /// playlist so the UI never flashes `Detail::Page` or another tab's detail.
    fn open_default_library(&mut self, id: i64) {
        self.default_library_bg_failed = None;
        self.clear_opened_locate_state();
        self.details.base.clear();
        self.details.base.push((Detail::Playlist, id));
        self.base_is_default_library = true;
        self.open_playlist(id, None, true);
    }

    /// `kind` `id` opened over what is open; opened already on top, nothing
    /// more.
    fn push(&mut self, kind: Detail, id: i64) {
        if !self.details.overlay_active && !self.on_library_page && self.base_is_default_library {
            self.details.base.clear();
            self.base_is_default_library = false;
            self.default_library_bg_failed = None;
        }
        self.details.push(kind.clone(), id);
        if !self.details.overlay_active {
            self.base_is_default_library = self.on_library_page
                && self.details.base.len() == 1
                && kind == Detail::Playlist
                && self.configured_default_playlist() == Some(id);
            if !self.base_is_default_library {
                self.default_library_bg_failed = None;
            }
        }
        let base = self.details.base_detail();
        let overlay = self.details.overlay_detail();
        let detail_default_library = self.base_is_default_library;
        self.shared.update(|s| {
            match kind {
                Detail::Playlist if s.opened.as_ref().map(|list| list.id) != Some(id) => {
                    s.opened_scroll_key.clear();
                }
                Detail::Album if s.album.as_ref().map(|album| album.id) != Some(id) => {
                    s.album_scroll_key.clear();
                }
                Detail::Artist if s.artist.as_ref().map(|artist| artist.id) != Some(id) => {
                    s.artist_scroll_key.clear();
                }
                Detail::User if s.user.as_ref().map(|user| user.id) != Some(id) => {
                    s.user_scroll_key.clear();
                }
                Detail::Account => {
                    s.account_scroll_key = scroll_key("account", id);
                }
                _ => {}
            }
            s.detail = base;
            s.overlay_detail = overlay;
            s.detail_default_library = detail_default_library;
            if kind != Detail::Album {
                s.album_comments_open = false;
            }
        });
    }

    /// Publish both detail layers and load the active top entry again when
    /// what it shows was replaced by another of its kind.
    fn sync_details(&mut self) {
        let base = self.details.base_detail();
        let overlay = self.details.overlay_detail();
        let overlay_active = self.details.overlay_active;
        let Some((kind, id)) = self.details.active_top() else {
            self.cancel_open();
            self.open_incomplete = None;
            self.base_is_default_library = false;
            self.default_library_bg_failed = None;
            self.clear_opened_locate_state();
            self.reset_album_extras();
            return self.shared.update(|s| {
                s.detail = Detail::Page;
                s.overlay_detail = Detail::Page;
                s.detail_overlay = overlay_active;
                s.detail_default_library = false;
                s.opened = None;
                s.opened_scroll_key.clear();
                s.opened_loading = false;
                s.opened_more = false;
                s.opened_loaded = 0;
                s.opened_total = 0;
                s.opened_has_current = false;
                s.opened_locating = false;
                s.album = None;
                s.album_scroll_key.clear();
                s.artist = None;
                s.artist_scroll_key.clear();
                s.user = None;
                s.user_scroll_key.clear();
                s.user_loading = false;
                s.user_error.clear();
            });
        };
        if kind != Detail::Playlist {
            self.cancel_open_for_leave();
        }
        let shown = self.shared.read(|s| match kind {
            Detail::Playlist => s.opened.as_ref().map(|list| list.id),
            Detail::Album => s.album.as_ref().map(|album| album.id),
            Detail::Artist => s.artist.as_ref().map(|artist| artist.id),
            Detail::User => s.user.as_ref().map(|user| user.id),
            Detail::Account => Some(id),
            Detail::Page => None,
        });
        if !overlay_active {
            let default_id = self.configured_default_playlist();
            self.base_is_default_library = self.details.base.len() == 1
                && kind == Detail::Playlist
                && default_id == Some(id)
                && (self.on_library_page || self.base_is_default_library);
            if !self.base_is_default_library {
                self.default_library_bg_failed = None;
            }
        }
        let detail_default_library = self.base_is_default_library;
        self.shared.update(|s| {
            if shown != Some(id) {
                match kind {
                    Detail::Playlist => s.opened_scroll_key.clear(),
                    Detail::Album => s.album_scroll_key.clear(),
                    Detail::Artist => s.artist_scroll_key.clear(),
                    Detail::User => s.user_scroll_key.clear(),
                    Detail::Account | Detail::Page => {}
                }
            }
            s.detail = base;
            s.overlay_detail = overlay;
            s.detail_overlay = overlay_active;
            s.detail_default_library = detail_default_library;
            if kind != Detail::Album {
                s.album_comments_open = false;
            }
        });
        let reload_playlist = kind == Detail::Playlist && self.open_incomplete == Some(id);
        if shown != Some(id) || reload_playlist {
            match kind {
                Detail::Playlist => self.open(id, None),
                Detail::Album => self.load_album(id),
                Detail::Artist => self.load_artist(id),
                Detail::User => self.load_user(id),
                Detail::Account | Detail::Page => {}
            }
        }
    }

    /// The songs of the range chosen on the account page.
    fn show_top_songs(&self) {
        let (all, week) = (self.top_all.clone(), self.top_week.clone());
        self.shared.update(|s| {
            s.top_songs = if s.top_range == TopRange::Week { week } else { all };
            s.has_top_songs = !s.top_songs.is_empty();
        });
    }

    /// What NetEase says of the account, and which years have a report:
    /// asked each time, so a new report shows the day it is up.
    fn load_profile(&self) {
        let (client, http, jobs, id) = (enji_kit::client(), self.http().clone(), self.jobs.clone(), self.uid);
        tokio::spawn(async move {
            let uid = param(id);
            let by_uid = enji_kit::query().param("uid", &uid);
            let nothing = enji_kit::query();
            let all_time = enji_kit::query().param("uid", &uid).param("type", "0");
            let this_week = enji_kit::query().param("uid", &uid).param("type", "1");
            let this_year = i64::from(chrono::Datelike::year(&chrono::Local::now()));
            let (detail, total, level, counts, vip, years, all, week, medals, search_reports, history_reports) = tokio::join!(
                client.user_detail(&by_uid),
                client.listen_data_total(&nothing),
                client.user_level(&nothing),
                client.user_subcount(&nothing),
                client.vip_info(&by_uid),
                client.listen_data_year_report(&nothing),
                client.user_record(&all_time),
                client.user_record(&this_week),
                client.user_medal(&by_uid),
                annual_report::fetch_search_reports(&client),
                annual_report::fetch_history_reports(&client, this_year),
            );
            let body = |answer: Result<ncm_api_rs::ApiResponse, _>| answer.map(|answer| answer.body).unwrap_or(Value::Null);
            let (level, counts, vip) = (body(level), body(counts), body(vip));
            let years_body = body(years);
            let medals = body(medals);
            let seconds = body(total)["data"]["totalDuration"].as_i64().unwrap_or(0);
            let report_urls = annual_report::resolve_reports(
                &client,
                &http,
                &years_body,
                search_reports,
                history_reports,
                this_year,
            )
            .await;
            let (profile, gender, birthday, province, city) = match detail {
                Ok(detail) => {
                    let p = &detail.body["profile"];
                    (
                        Some(profile_of(id, &detail.body, seconds, &level, &counts, &vip)),
                        p["gender"].as_i64().unwrap_or(0),
                        p["birthday"].as_i64().unwrap_or(-1),
                        p["province"].as_i64().unwrap_or(110000),
                        p["city"].as_i64().unwrap_or(110101),
                    )
                }
                Err(_) => (None, 0, -1, 110000, 110101),
            };
            let member = vip["data"]
                .is_object()
                .then(|| vip["data"]["redVipLevel"].as_i64().unwrap_or(0) > 0);
            let read = AccountRead {
                profile,
                member,
                gender,
                birthday,
                province,
                city,
                years: listen_years(&years_body, &report_urls),
                report_urls,
                top_all: top_songs(&body(all)["allData"]),
                top_week: top_songs(&body(week)["weekData"]),
                medal_count: medals["data"]["medalNum"].as_i64().unwrap_or(0),
                medals: medals_of(&medals),
            };
            let _ = jobs.send(Job::ProfileRead(Box::new(read)));
        });
    }

    fn reset_album_extras(&mut self) {
        self.album_comments_generation += 1;
        self.album_sub_generation += 1;
        self.album_comments_for = 0;
        self.album_comments_page = 0;
        self.shared.update(|s| {
            s.album_subscribed = false;
            s.album_sub_busy = false;
            s.album_comments_open = false;
            s.album_comments.clear();
            s.album_has_comments = false;
            s.album_comments_total = 0;
            s.album_comments_loading = false;
            s.album_comments_more = false;
        });
    }

    fn toggle_album_subscribe(&mut self) {
        self.ensure_online();
        let (netease, signed_in, album_id, subscribed, busy) = self.shared.read(|s| {
            (
                s.netease,
                s.login == Login::In,
                s.album.as_ref().map_or(0, |album| album.id),
                s.album_subscribed,
                s.album_sub_busy,
            )
        });
        if !netease || album_id <= 0 || busy {
            return;
        }
        if !signed_in {
            self.shared.fail("登录后才能收藏专辑");
            return;
        }
        let want = !subscribed;
        self.album_sub_generation += 1;
        let generation = self.album_sub_generation;
        self.shared.update(|s| {
            s.album_subscribed = want;
            s.album_sub_busy = true;
        });
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        tokio::spawn(async move {
            let query = enji_kit::query()
                .param("id", &param(album_id))
                .param("t", if want { "1" } else { "0" });
            let fallback = if want { "收藏专辑失败" } else { "取消收藏专辑失败" };
            let (ok, message) = match client.album_sub(&query).await {
                Ok(r) if r.body["code"].as_i64() == Some(200) => (true, None),
                Ok(r) => (false, Some(refusal(&r.body, fallback))),
                Err(e) => (false, Some(format!("{fallback}：{e}"))),
            };
            let _ = jobs.send(Job::AlbumSubFinished {
                id: album_id,
                generation,
                want,
                ok,
                message,
            });
        });
    }

    fn open_album_comments(&mut self) {
        self.ensure_online();
        let album_id = self.shared.read(|s| {
            s.netease
                .then(|| s.album.as_ref().map(|album| album.id))
                .flatten()
                .unwrap_or(0)
        });
        if album_id <= 0 {
            return;
        }
        self.shared.update(|s| s.album_comments_open = true);
        if self.album_comments_for != album_id {
            self.album_comments_for = album_id;
            self.album_comments_page = 0;
            self.load_album_comments(album_id, 1);
        }
    }

    fn load_album_comments(&mut self, album: i64, page: u32) {
        let valid = self.shared.read(|s| {
            s.netease && album > 0 && s.album.as_ref().is_some_and(|one| one.id == album)
        });
        if !valid {
            return;
        }
        self.album_comments_generation += 1;
        let generation = self.album_comments_generation;
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        self.shared.update(|s| s.album_comments_loading = true);
        tokio::spawn(async move {
            let query = enji_kit::query()
                .param("type", "3")
                .param("id", &param(album))
                .param("sortType", "2")
                .param("pageNo", &param(page))
                .param("pageSize", "30");
            let result = client
                .comment_new(&query)
                .await
                .map(|r| r.body["data"].clone())
                .map_err(|e| e.to_string());
            let _ = jobs.send(Job::AlbumCommentsLoaded {
                album,
                generation,
                page,
                result,
            });
        });
    }

    fn open_artists(&mut self, artists: Vec<SongArtist>) {
        if !self.shared.read(|s| s.netease) {
            return;
        }
        match artists.as_slice() {
            [] => {}
            [only] => self.handle(Job::OpenArtist(only.id)),
            _ => self.shared.update(|s| {
                s.artist_picker_items = artists;
                s.artist_picker_open = true;
            }),
        }
    }

    fn load_album(&mut self, id: i64) {
        self.album_comments_generation += 1;
        self.album_sub_generation += 1;
        self.album_comments_for = 0;
        self.album_comments_page = 0;
        let (client, shared) = (enji_kit::client(), self.shared.clone());
        shared.update(|s| {
            let fallback_sub = s.collected_albums.iter().any(|album| album.id == id);
            s.album = Some(enji_protocol::enji::Album {
                id,
                name: String::new(),
                cover: MediaSource::new(""),
                detail: String::new(),
                artist_id: 0,
            });
            s.album_scroll_key = scroll_key("album", id);
            s.album_songs.clear();
            s.album_description.clear();
            s.album_artist.clear();
            s.album_meta.clear();
            s.album_loading = true;
            s.album_subscribed = fallback_sub;
            s.album_sub_busy = false;
            s.album_comments_open = false;
            s.album_comments.clear();
            s.album_has_comments = false;
            s.album_comments_total = 0;
            s.album_comments_loading = false;
            s.album_comments_more = false;
        });
        tokio::spawn(async move {
            let query = enji_kit::query().param("id", &param(id));
            let (found, dynamic) = tokio::join!(
                client.album(&query),
                client.album_detail_dynamic(&query),
            );
            let dyn_body = dynamic
                .ok()
                .filter(|r| r.body["code"].as_i64().unwrap_or(200) == 200)
                .map(|r| r.body);
            let dyn_sub = dyn_body.as_ref().and_then(|body| body["isSub"].as_bool());
            let dyn_comments = dyn_body
                .as_ref()
                .and_then(|body| body["commentCount"].as_i64())
                .filter(|&count| count >= 0);
            let still_open = |s: &State| s.album.as_ref().is_some_and(|album| album.id == id);
            match found {
                Ok(r) => shared.update(|s| {
                    if !still_open(s) {
                        return;
                    }
                    let info = &r.body["album"];
                    s.album = Some(convert::album(info));
                    s.album_scroll_key = scroll_key("album", id);
                    s.album_artist = info["artist"]["name"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            info["artists"]
                                .as_array()
                                .map(|all| {
                                    all.iter()
                                        .filter_map(|one| {
                                            one["name"].as_str().filter(|n| !n.is_empty())
                                        })
                                        .collect::<Vec<_>>()
                                        .join(" / ")
                                })
                                .unwrap_or_default()
                        });
                    s.album_meta = convert::album_meta(info);
                    s.album_description = info["description"].as_str().unwrap_or("").trim().to_string();
                    s.album_songs = convert::songs(&r.body["songs"], &Value::Null);
                    enji_kit::dress_all(&mut s.album_songs);
                    if !s.album_sub_busy {
                        s.album_subscribed = dyn_sub
                            .unwrap_or_else(|| s.collected_albums.iter().any(|album| album.id == id));
                    }
                    if let Some(count) = dyn_comments && !s.album_has_comments {
                        s.album_comments_total = count;
                    }
                    s.album_loading = false;
                }),
                Err(e) => {
                    shared.update(|s| s.album_loading = false);
                    shared.fail(format!("专辑加载失败：{e}"));
                }
            }
        });
    }

    fn load_artist(&self, id: i64) {
        let (client, shared) = (enji_kit::client(), self.shared.clone());
        shared.update(|s| {
            s.artist = Some(enji_protocol::enji::Artist {
                id,
                name: String::new(),
                picture: MediaSource::new(""),
                detail: String::new(),
            });
            s.artist_scroll_key = scroll_key("artist", id);
            s.artist_songs.clear();
            s.artist_albums.clear();
            s.artist_description.clear();
            s.artist_loading = true;
        });
        tokio::spawn(async move {
            let id_text = param(id);
            let (about, albums_query) = (enji_kit::query().param("id", &id_text), enji_kit::query().param("id", &id_text).param("limit", "60"));
            let (found, albums) = tokio::join!(client.artists(&about), client.artist_album(&albums_query));
            let still_open = |s: &State| s.artist.as_ref().is_some_and(|artist| artist.id == id);
            match found {
                Ok(r) => shared.update(|s| {
                    if !still_open(s) {
                        return;
                    }
                    let info = &r.body["artist"];
                    s.artist = Some(convert::artist(info));
                    s.artist_scroll_key = scroll_key("artist", id);
                    s.artist_description = info["briefDesc"].as_str().unwrap_or("").trim().to_string();
                    s.artist_songs = convert::songs(&r.body["hotSongs"], &Value::Null);
                    enji_kit::dress_all(&mut s.artist_songs);
                    if let Ok(r) = &albums {
                        s.artist_albums = list(&r.body["hotAlbums"], convert::album);
                    }
                    s.artist_loading = false;
                }),
                Err(e) => {
                    shared.update(|s| s.artist_loading = false);
                    shared.fail(format!("歌手加载失败：{e}"));
                }
            }
        });
    }

    fn load_user(&self, id: i64) {
        let (client, shared, self_uid) = (enji_kit::client(), self.shared.clone(), self.uid);
        shared.update(|s| {
            s.user = Some(User {
                id,
                nickname: String::new(),
                avatar: MediaSource::new(""),
                signature: String::new(),
            });
            s.user_scroll_key = scroll_key("user", id);
            s.user_level = 0;
            s.user_follows.clear();
            s.user_followeds.clear();
            s.user_listen_songs.clear();
            s.user_years.clear();
            s.user_created_playlists.clear();
            s.user_has_created_playlists = false;
            s.user_subscribed_playlists.clear();
            s.user_has_subscribed_playlists = false;
            s.user_top_songs.clear();
            s.user_has_top_songs = false;
            s.user_error.clear();
            s.user_loading = true;
        });
        tokio::spawn(async move {
            let uid = param(id);
            let by_uid = enji_kit::query().param("uid", &uid);
            let playlist_query = enji_kit::query().param("uid", &uid).param("limit", "100");
            let record_query = enji_kit::query().param("uid", &uid).param("type", "0");
            let (detail, playlists, records) = tokio::join!(
                client.user_detail(&by_uid),
                client.user_playlist(&playlist_query),
                client.user_record(&record_query),
            );
            let still_open = |s: &State| s.user.as_ref().is_some_and(|user| user.id == id);

            let (created, subscribed) = match playlists {
                Ok(r) => {
                    let mut created = Vec::new();
                    let mut subscribed = Vec::new();
                    for one in r.body["playlist"].as_array().into_iter().flatten() {
                        let is_creator = one["creator"]["userId"].as_i64() == Some(id);
                        let list = Playlist {
                            owned: is_creator && self_uid != 0 && self_uid == id,
                            liked: is_creator && one["specialType"].as_i64() == Some(5),
                            ..convert::playlist(one)
                        };
                        if is_creator {
                            created.push(list);
                        } else {
                            subscribed.push(list);
                        }
                    }
                    (created, subscribed)
                }
                Err(_) => (Vec::new(), Vec::new()),
            };

            let mut top = match records {
                Ok(r) if r.body["code"].as_i64() == Some(200) => top_songs(&r.body["allData"]),
                _ => Vec::new(),
            };
            for song in &mut top {
                enji_kit::copies::dress(song);
            }

            match detail {
                Ok(r) if r.body["profile"].is_object() => shared.update(|s| {
                    if !still_open(s) {
                        return;
                    }
                    let profile = &r.body["profile"];
                    let mut user = convert::user(profile);
                    if user.id <= 0 {
                        user.id = id;
                    }
                    let days = r.body["createDays"].as_i64().unwrap_or(0);
                    s.user = Some(user);
                    s.user_scroll_key = scroll_key("user", id);
                    s.user_level = r.body["level"].as_i64().unwrap_or(0);
                    s.user_follows = grouped(profile["follows"].as_i64().unwrap_or(0));
                    s.user_followeds = grouped(profile["followeds"].as_i64().unwrap_or(0));
                    s.user_listen_songs = grouped(r.body["listenSongs"].as_i64().unwrap_or(0));
                    s.user_years = if days > 0 {
                        format!("{:.1}", days as f64 / 365.25)
                    } else {
                        String::new()
                    };
                    s.user_has_created_playlists = !created.is_empty();
                    s.user_created_playlists = created;
                    s.user_has_subscribed_playlists = !subscribed.is_empty();
                    s.user_subscribed_playlists = subscribed;
                    s.user_has_top_songs = !top.is_empty();
                    s.user_top_songs = top;
                    s.user_error.clear();
                    s.user_loading = false;
                }),
                Ok(_) => {
                    let mut open = false;
                    shared.update(|s| {
                        if !still_open(s) {
                            return;
                        }
                        open = true;
                        s.user_loading = false;
                        s.user_error = "未能读取该用户信息".to_string();
                    });
                    if open {
                        shared.fail("未能读取该用户信息");
                    }
                }
                Err(e) => {
                    let message = format!("用户加载失败：{e}");
                    let mut open = false;
                    shared.update(|s| {
                        if !still_open(s) {
                            return;
                        }
                        open = true;
                        s.user_loading = false;
                        s.user_error = message.clone();
                    });
                    if open {
                        shared.fail(message);
                    }
                }
            }
        });
    }

    // MARK: Playlists of the account & device

    fn publish_local_playlists(&self) {
        let liked = self.local_playlists.liked_summary();
        let lists = self.local_playlists.list_summaries();
        self.shared.update(|s| {
            s.local_liked_list = Some(liked);
            s.has_local_playlists = !lists.is_empty();
            s.local_playlists = lists;
        });
    }

    fn refresh_opened_local_playlist(&mut self, id: i64) {
        if !crate::playlists::is_local(id) {
            return;
        }
        if !self.shared.read(|s| s.opened.as_ref().is_some_and(|list| list.id == id)) {
            return;
        }
        let Some(rec) = self.local_playlists.record(id) else {
            return;
        };
        let summary = rec.summary();
        let description = rec.description.clone();
        let meta = rec.meta();
        let mut songs = self.local_playlists.songs(id).unwrap_or_default();
        self.shared.update(|s| {
            if !s.opened.as_ref().is_some_and(|list| list.id == id) {
                return;
            }
            s.opened = Some(summary);
            s.opened_scroll_key = scroll_key("playlist", id);
            s.opened_description = description;
            s.opened_owner_id = 0;
            s.opened_owner.clear();
            s.opened_owner_avatar = MediaSource::new("");
            s.opened_meta = meta;
            s.opened_owned = true;
            s.opened_is_default = s.default_playlist == id;
            arrange(&mut songs, &s.order, s.order_reversed);
            let len = songs.len() as i64;
            s.opened_songs = songs;
            s.opened_loading = false;
            s.opened_more = false;
            s.opened_loaded = len;
            s.opened_total = len;
            s.opened_has_current = opened_has_current_in(s, &HashSet::new());
            s.opened_locating = false;
        });
    }

    fn is_song_liked(&self, song: &Song) -> bool {
        if song.id == 0 && song.file.is_empty() {
            return false;
        }
        let use_netease = song.id > 0 && self.shared.read(|s| s.netease && s.login == Login::In);
        if use_netease {
            self.liked.contains(&song.id)
        } else {
            self.local_playlists.is_liked(song)
        }
    }

    fn sync_current_liked(&self) {
        let current = self.shared.read(|s| s.current.clone());
        let liked = current.as_ref().is_some_and(|song| self.is_song_liked(song));
        self.shared.update(|s| s.current_liked = liked);
        self.show_now_playing(None);
    }

    /// Add the song being chosen for to the playlist `id`.
    fn add_to_playlist(&mut self, id: i64) {
        let Some(song) = self.shared.read(|s| s.adding.clone()) else { return };
        if crate::playlists::is_local(id) {
            self.shared.update(|s| s.adding = None);
            match self.local_playlists.add_song(id, song) {
                Ok((name, true)) => {
                    self.publish_local_playlists();
                    self.refresh_opened_local_playlist(id);
                    if crate::playlists::is_local_liked(id) {
                        self.sync_current_liked();
                    }
                    self.shared.tell(format!("已加入歌单「{name}」"));
                }
                Ok((name, false)) => {
                    self.shared.tell(format!("已在歌单「{name}」中"));
                }
                Err(message) => self.shared.fail(message),
            }
            return;
        }
        if song.id <= 0 {
            return self.shared.fail("本地歌曲需先匹配网易云歌曲，或加入本地歌单");
        }
        if self.uid == 0 {
            return self.shared.fail("登录后才能把歌曲加入网易云歌单");
        }
        self.mark_playlist_dirty(id);
        let name = self.shared.read(|s| s.mine.iter().find(|list| list.id == id).map(|list| list.name.clone()).unwrap_or_default());
        self.shared.update(|s| s.adding = None);
        let (client, shared, jobs) = (enji_kit::client(), self.shared.clone(), self.jobs.clone());
        tokio::spawn(async move {
            let query = enji_kit::query().param("op", "add").param("pid", &param(id)).param("tracks", &param(song.id));
            match client.playlist_tracks(&query).await {
                Ok(r) if r.body["code"].as_i64().or(r.body["body"]["code"].as_i64()) == Some(200) => {
                    shared.tell(format!("已加入歌单「{name}」"));
                    let _ = jobs.send(Job::Refresh);
                }
                Ok(r) => shared.fail(refusal(&r.body, "没能加入歌单")),
                Err(e) => shared.fail(format!("没能加入歌单：{e}")),
            }
        });
    }

    /// Take the song at `index` out of the open playlist, the account's own.
    fn remove_from_playlist(&mut self, index: usize) {
        let found = self.shared.read(|s| {
            let list = s.opened.as_ref().filter(|_| s.opened_owned)?;
            Some((list.id, s.opened_songs.get(index)?.clone()))
        });
        let Some((id, song)) = found else { return };
        if crate::playlists::is_local(id) {
            if let Some((_, true)) = self.local_playlists.remove_song(id, &song) {
                self.publish_local_playlists();
                self.refresh_opened_local_playlist(id);
                if crate::playlists::is_local_liked(id) {
                    self.sync_current_liked();
                }
            }
            return;
        }
        self.mark_playlist_dirty(id);
        let (client, shared, kept, uid) = (enji_kit::client(), self.shared.clone(), self.kept.clone(), self.uid);
        tokio::spawn(async move {
            let query = enji_kit::query().param("op", "del").param("pid", &param(id)).param("tracks", &param(song.id));
            match client.playlist_tracks(&query).await {
                Ok(r) if r.body["code"].as_i64().or(r.body["body"]["code"].as_i64()) == Some(200) => {
                    if let Some(entry) = kept.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&(uid, id)) {
                        entry.songs.retain(|one| one.id != song.id);
                        entry.changed = 0;
                    }
                    shared.update(|s| {
                        if s.opened.as_ref().is_some_and(|list| list.id == id) {
                            let kept = s.opened_songs.iter().filter(|one| one.id != song.id).cloned();
                            s.opened_songs = renumbered(kept.collect::<Vec<_>>());
                            s.opened_loaded = s.opened_songs.len() as i64;
                            if !s.opened_more {
                                s.opened_total = s.opened_songs.len() as i64;
                            }
                            s.opened_has_current = s.current_id != 0
                                && s.opened_songs.iter().any(|one| one.id == s.current_id);
                        }
                    });
                }
                Ok(r) => shared.fail(refusal(&r.body, "没能从歌单中删除")),
                Err(e) => shared.fail(format!("没能从歌单中删除：{e}")),
            }
        });
    }

    fn create_playlist(&mut self, name: String) {
        let (local, pending_song) = self.shared.read(|s| {
            let local = s.naming_local || !s.netease || s.login != Login::In;
            (local, s.adding.clone())
        });
        self.shared.update(|s| s.naming = false);
        if local {
            let created = self.local_playlists.create(name.clone());
            if let Some(song) = pending_song {
                let _ = self.local_playlists.add_song(created.id, song);
                self.shared.update(|s| s.adding = None);
                self.publish_local_playlists();
                self.shared.tell(format!("已新建并加入歌单「{name}」"));
            } else {
                self.publish_local_playlists();
                self.shared.tell(format!("已新建歌单「{name}」"));
            }
            return;
        }
        if self.uid == 0 {
            return self.shared.fail("登录后才能新建网易云歌单");
        }
        let (client, shared, jobs) = (enji_kit::client(), self.shared.clone(), self.jobs.clone());
        tokio::spawn(async move {
            match client.playlist_create(&enji_kit::query().param("name", &name)).await {
                Ok(r) if r.body["code"].as_i64() == Some(200) => {
                    shared.tell(format!("已新建歌单「{name}」"));
                    let _ = jobs.send(Job::Refresh);
                }
                Ok(r) => shared.fail(refusal(&r.body, "没能新建歌单")),
                Err(e) => shared.fail(format!("没能新建歌单：{e}")),
            }
        });
    }

    /// Delete the playlist that was asked about.
    fn delete_playlist(&mut self) {
        let Some(list) = self.shared.read(|s| s.deleting.clone()) else { return };
        self.shared.update(|s| s.deleting = None);
        if crate::playlists::is_local(list.id) {
            if self.local_playlists.delete(list.id).is_none() {
                return;
            }
            let was_opened = self.shared.read(|s| s.opened.as_ref().is_some_and(|one| one.id == list.id));
            if was_opened {
                self.cancel_open();
                self.open_incomplete = None;
                self.clear_opened_locate_state();
            }
            let was_default = self.shared.read(|s| s.default_playlist == list.id);
            if was_default && self.base_is_default_library {
                self.base_is_default_library = false;
                self.default_library_bg_failed = None;
                self.details.base.clear();
            } else if was_opened {
                self.details.remove_kind(&Detail::Playlist);
            }
            self.publish_local_playlists();
            self.shared.update(|s| {
                if s.default_playlist == list.id {
                    s.default_playlist = 0;
                    s.opened_is_default = false;
                    s.detail_default_library = false;
                    save_settings(s);
                }
                if s.opened.as_ref().is_some_and(|one| one.id == list.id) {
                    s.opened = None;
                    s.opened_scroll_key.clear();
                    s.opened_loading = false;
                    s.opened_more = false;
                    s.opened_loaded = 0;
                    s.opened_total = 0;
                    s.opened_has_current = false;
                    s.opened_locating = false;
                    s.playlist_edit_open = false;
                }
            });
            self.sync_details();
            self.shared.tell(format!("已删除歌单「{}」", list.name));
            return;
        }
        if self.shared.read(|s| s.opened.as_ref().is_some_and(|one| one.id == list.id)) {
            self.cancel_open();
            self.open_incomplete = None;
        }
        let (client, shared, kept, uid) = (enji_kit::client(), self.shared.clone(), self.kept.clone(), self.uid);
        tokio::spawn(async move {
            match client.playlist_delete(&enji_kit::query().param("id", &param(list.id))).await {
                Ok(r) if r.body["code"].as_i64() == Some(200) => {
                    kept.lock().unwrap_or_else(|e| e.into_inner()).remove(&(uid, list.id));
                    let list_id = list.id;
                    tokio::task::spawn_blocking(move || playlist::remove_cache(uid, list_id));
                    shared.update(|s| {
                        s.mine.retain(|one| one.id != list.id);
                        sort_playlists(s);
                        if s.opened.as_ref().is_some_and(|one| one.id == list.id) {
                            s.opened = None;
                            s.opened_scroll_key.clear();
                            s.opened_loading = false;
                            s.opened_more = false;
                            s.opened_loaded = 0;
                            s.opened_total = 0;
                            s.opened_has_current = false;
                            s.opened_locating = false;
                        }
                    });
                    shared.tell(format!("已删除歌单「{}」", list.name));
                }
                Ok(r) => shared.fail(refusal(&r.body, "没能删除歌单")),
                Err(e) => shared.fail(format!("没能删除歌单：{e}")),
            }
        });
    }

    // MARK: Lists

    /// The account's playlists and saved albums again.
    fn refresh(&self) {
        self.refresh_playlists();
        self.refresh_albums();
    }

    /// The account's playlists again.
    fn refresh_playlists(&self) {
        let (shared, jobs, uid) = (self.shared.clone(), self.jobs.clone(), self.uid);
        if uid <= 0 || !shared.read(|s| s.netease) {
            return;
        }
        tokio::spawn(async move {
            let found = enji_kit::client()
                .user_playlist(&enji_kit::query().param("uid", &param(uid)).param("limit", "100"))
                .await;
            match found {
                Ok(r) => {
                    shared.update(|s| {
                        s.mine = r.body["playlist"]
                            .as_array()
                            .map(|all| {
                                all.iter()
                                    .map(|one| Playlist {
                                        owned: one["creator"]["userId"].as_i64() == Some(uid),
                                        // NetEase marks the account's liked songs so.
                                        liked: one["specialType"].as_i64() == Some(5),
                                        ..convert::playlist(one)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        sort_playlists(s);
                    });
                    let _ = jobs.send(Job::PlaylistsRefreshed);
                }
                Err(_) => shared.fail("连不上网易云音乐，检查一下网络"),
            }
        });
    }

    /// The account's saved albums again, paging through `/api/album/sublist`.
    fn refresh_albums(&self) {
        const PAGE_SIZE: usize = 100;
        const MAX_PAGES: usize = 20;
        let (shared, jobs, uid) = (self.shared.clone(), self.jobs.clone(), self.uid);
        if uid <= 0 || !shared.read(|s| s.netease) {
            return;
        }
        tokio::spawn(async move {
            let client = enji_kit::client();
            let mut albums = Vec::new();
            let mut seen = HashSet::new();
            let mut offset = 0usize;
            for page in 0..MAX_PAGES {
                let query = enji_kit::query()
                    .param("limit", &param(PAGE_SIZE))
                    .param("offset", &param(offset));
                let Ok(r) = client.album_sublist(&query).await else {
                    if page == 0 {
                        return;
                    }
                    break;
                };
                if r.body["code"].as_i64().is_some_and(|code| code != 200) {
                    if page == 0 {
                        return;
                    }
                    break;
                }
                let Some(items) = r.body["data"].as_array() else {
                    if page == 0 {
                        return;
                    }
                    break;
                };
                if items.is_empty() {
                    break;
                }
                let mut added = 0usize;
                for one in items {
                    let album = convert::album(one);
                    if album.id > 0 && seen.insert(album.id) {
                        albums.push(album);
                        added += 1;
                    }
                }
                offset += items.len();
                let has_more = r.body["hasMore"].as_bool().unwrap_or(false);
                if !has_more || added == 0 {
                    break;
                }
            }
            let _ = jobs.send(Job::AlbumsRefreshed { uid, albums });
        });
    }

    fn cancel_open(&mut self) {
        self.open_generation = self.open_generation.wrapping_add(1);
        if let Some(task) = self.open_task.take() {
            task.abort();
        }
        self.opened_track_ids.clear();
        self.pending_playlist_locate = None;
    }

    fn clear_opened_locate_state(&mut self) {
        self.opened_track_ids.clear();
        self.pending_playlist_locate = None;
        self.last_playlist_locate = None;
    }

    fn sync_opened_current(&mut self) {
        let track_ids = &self.opened_track_ids;
        let (opened_id, current_id) = self.shared.read(|s| (s.opened.as_ref().map(|p| p.id), s.current_id));
        if self.pending_playlist_locate.is_some_and(|(pid, sid)| opened_id != Some(pid) || current_id != sid) {
            self.pending_playlist_locate = None;
        }
        if self.last_playlist_locate.is_some_and(|(pid, sid, _)| opened_id != Some(pid) || current_id != sid) {
            self.last_playlist_locate = None;
        }
        let locating = self.pending_playlist_locate.is_some();
        self.shared.update(|s| {
            s.opened_has_current = opened_has_current_in(s, track_ids);
            s.opened_locating = locating;
        });
    }

    fn locate_current_in_playlist(&mut self, advance: bool) {
        let track_ids = &self.opened_track_ids;
        let snapshot = self.shared.read(|s| {
            let pid = s.opened.as_ref().map(|p| p.id)?;
            if s.current_id == 0 {
                return None;
            }
            let matches = playlist_match_indices(&s.opened_songs, s.current_id);
            let loading_or_more = s.opened_loading || s.opened_more;
            let needs_final_sort = playlist_needs_final_sort(s);
            let in_outline = loading_or_more && track_ids.contains(&s.current_id);
            Some((pid, s.current_id, matches, needs_final_sort, in_outline))
        });
        let Some((pid, song_id, matches, needs_final_sort, in_outline)) = snapshot else {
            self.pending_playlist_locate = None;
            self.shared.update(|s| s.opened_locating = false);
            return;
        };
        if !needs_final_sort && !matches.is_empty() {
            let prev = if advance {
                self.last_playlist_locate
                    .filter(|&(last_pid, last_sid, _)| last_pid == pid && last_sid == song_id)
                    .map(|(_, _, idx)| idx)
            } else {
                None
            };
            let target = next_match_index(&matches, prev);
            self.last_playlist_locate = Some((pid, song_id, target));
            self.pending_playlist_locate = None;
            self.shared.update(|s| {
                s.opened_locate_index = target;
                s.opened_locate_tick = s.opened_locate_tick.wrapping_add(1);
                s.opened_locating = false;
            });
            return;
        }
        if in_outline {
            self.pending_playlist_locate = Some((pid, song_id));
            self.shared.update(|s| s.opened_locating = true);
        } else {
            self.pending_playlist_locate = None;
            self.shared.update(|s| s.opened_locating = false);
        }
    }

    fn fulfill_pending_playlist_locate(&mut self) {
        let Some((pid, song_id)) = self.pending_playlist_locate else {
            return;
        };
        let still_matches = self.shared.read(|s| {
            s.opened.as_ref().is_some_and(|p| p.id == pid) && s.current_id == song_id
        });
        if !still_matches {
            self.pending_playlist_locate = None;
            self.shared.update(|s| s.opened_locating = false);
            return;
        }
        self.locate_current_in_playlist(false);
    }

    fn cancel_open_for_leave(&mut self) {
        if self.open_task.is_some() {
            self.cancel_open();
            self.open_incomplete = self.shared.read(|s| s.opened.as_ref().map(|p| p.id));
            let track_ids = &self.opened_track_ids;
            self.shared.update(|s| {
                s.opened_loading = false;
                s.opened_more = false;
                s.opened_locating = false;
                s.opened_has_current = opened_has_current_in(s, track_ids);
            });
        }
    }

    /// Mark cached playlist `id` as stale so the next open runs an incremental
    /// `trackIds` diff instead of discarding all cached tracks.
    fn mark_playlist_dirty(&mut self, id: i64) {
        if let Some(entry) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&(self.uid, id)) {
            entry.changed = 0;
        }
        self.dirty_playlists.insert((self.uid, id));
    }

    /// Open the playlist `id`, restoring memory/disk cache immediately when
    /// available, otherwise showing metadata + the first screen first and
    /// streaming the remaining tracks concurrently in the background.
    fn open(&mut self, id: i64, known: Option<Playlist>) {
        self.open_playlist(id, known, false);
    }

    fn open_playlist(&mut self, id: i64, known: Option<Playlist>, as_default_library: bool) {
        if crate::playlists::is_local(id) {
            self.cancel_open();
            self.last_playlist_locate = None;
            self.open_incomplete = None;
            let Some(rec) = self.local_playlists.record(id) else {
                self.shared.fail("本地歌单不存在");
                return;
            };
            let summary = rec.summary();
            let description = rec.description.clone();
            let meta = rec.meta();
            let mut songs = self.local_playlists.songs(id).unwrap_or_default();
            let base_detail = self.details.base_detail();
            let overlay_detail = self.details.overlay_detail();
            let overlay_active = self.details.overlay_active;
            let library_page_active = self.on_library_page;
            self.shared.update(|s| {
                if as_default_library {
                    s.detail = base_detail;
                    s.overlay_detail = overlay_detail;
                    s.detail_overlay = overlay_active;
                    s.detail_default_library = true;
                    s.library_page_active = library_page_active;
                    if !overlay_active {
                        s.album = None;
                        s.album_scroll_key.clear();
                        s.artist = None;
                        s.artist_scroll_key.clear();
                        s.user = None;
                        s.user_scroll_key.clear();
                        s.user_loading = false;
                        s.user_error.clear();
                    }
                }
                s.opened = Some(summary);
                s.opened_scroll_key = scroll_key("playlist", id);
                s.opened_description = description;
                s.opened_owner_id = 0;
                s.opened_owner.clear();
                s.opened_owner_avatar = MediaSource::new("");
                s.opened_meta = meta;
                s.opened_owned = true;
                s.opened_is_default = s.default_playlist == id;
                arrange(&mut songs, &s.order, s.order_reversed);
                let len = songs.len() as i64;
                s.opened_songs = songs;
                s.opened_loading = false;
                s.opened_more = false;
                s.opened_loaded = len;
                s.opened_total = len;
                s.opened_has_current = opened_has_current_in(s, &HashSet::new());
                s.opened_locating = false;
            });
            let _ = self.jobs.send(Job::Opened(id));
            return;
        }
        self.cancel_open();
        self.last_playlist_locate = None;
        let generation = self.open_generation;
        self.open_incomplete = Some(id);
        let client = enji_kit::client();
        let (jobs, uid) = (self.jobs.clone(), self.uid);
        let before_mem = self.kept.lock().unwrap_or_else(|e| e.into_inner()).get(&(uid, id)).cloned();
        let is_dirty = self.dirty_playlists.remove(&(uid, id));
        let (start_order, start_reversed) = self.shared.read(|s| (s.order.clone(), s.order_reversed));
        let base_detail = self.details.base_detail();
        let overlay_detail = self.details.overlay_detail();
        let overlay_active = self.details.overlay_active;
        let library_page_active = self.on_library_page;

        self.shared.update(|s| {
            if as_default_library {
                s.detail = base_detail;
                s.overlay_detail = overlay_detail;
                s.detail_overlay = overlay_active;
                s.detail_default_library = true;
                s.library_page_active = library_page_active;
                if !overlay_active {
                    s.album = None;
                    s.album_scroll_key.clear();
                    s.artist = None;
                    s.artist_scroll_key.clear();
                    s.user = None;
                    s.user_scroll_key.clear();
                    s.user_loading = false;
                    s.user_error.clear();
                }
            }
            let known = known.or_else(|| s.mine.iter().find(|p| p.id == id).cloned());
            s.opened = Some(known.unwrap_or(Playlist {
                id,
                name: String::new(),
                cover: MediaSource::new(""),
                detail: String::new(),
                owned: false,
                liked: false,
            }));
            s.opened_scroll_key = scroll_key("playlist", id);
            s.opened_owned = false;
            s.opened_is_default = s.default_playlist == id;
            s.opened_songs.clear();
            s.opened_description.clear();
            s.opened_owner_id = 0;
            s.opened_owner.clear();
            s.opened_owner_avatar = MediaSource::new("");
            s.opened_meta.clear();
            s.opened_loading = true;
            s.opened_more = false;
            s.opened_loaded = 0;
            s.opened_total = 0;
            s.opened_has_current = false;
            s.opened_locating = false;
            if let Some(before) = &before_mem {
                show_opened(s, id, &before.info, before.songs.clone(), uid);
                s.opened_has_current = opened_has_current_in(s, &HashSet::new());
            }
        });
        if before_mem.is_some() {
            let _ = jobs.send(Job::Opened(id));
        }

        self.open_task = Some(tokio::spawn(async move {
            let (before, had_cached) = match before_mem {
                Some(entry) => (Some(entry), true),
                None => match tokio::task::spawn_blocking(move || playlist::load_cache(uid, id)).await.ok().flatten() {
                    Some(disk) => {
                        let _ = jobs.send(Job::PlaylistCached { id, generation, entry: Box::new(disk.clone()) });
                        (Some(disk), true)
                    }
                    None => (None, false),
                },
            };

            let info = match playlist::fetch_outline(&client, id).await {
                Ok(info) => info,
                Err(message) => {
                    if had_cached {
                        let _ = jobs.send(Job::PlaylistLoadEnded { id, generation });
                    } else {
                        let _ = jobs.send(Job::PlaylistFailed { id, generation, message });
                    }
                    return;
                }
            };

            let changed = info["trackUpdateTime"].as_i64().unwrap_or(0);
            let tracks = playlist::parse_track_ids(&info);
            let track_ids: HashSet<i64> = tracks.iter().map(|entry| entry.id).collect();
            let slim = playlist::slim_info(&info);
            let _ = jobs.send(Job::PlaylistOutline { id, generation, info: slim.clone(), total: tracks.len(), track_ids });

            // Cache hit with matching `trackUpdateTime`: zero extra song_detail requests.
            if let Some(cached) = &before
                && !is_dirty
                && changed != 0
                && cached.changed == changed
                && cached.songs.len() == tracks.len()
            {
                let _ = jobs.send(Job::PlaylistUnchanged { id, generation, info: slim, changed });
                return;
            }

            // Cache hit with track updates: reuse cached songs and fetch only the diff.
            if let Some(cached) = &before
                && !cached.songs.is_empty()
                && !tracks.is_empty()
            {
                let mut pool: HashMap<i64, Song> = cached.songs.iter().map(|song| (song.id, song.clone())).collect();
                let missing: Vec<playlist::TrackEntry> = tracks.iter().copied().filter(|entry| !pool.contains_key(&entry.id)).collect();
                let (fetched, all_ok) = playlist::fetch_missing_map(&client, &missing).await;
                pool.extend(fetched);
                let canonical = playlist::assemble_diff(&tracks, &pool);
                let _ = jobs.send(Job::PlaylistBatch(Box::new(PlaylistBatch {
                    id,
                    generation,
                    info: slim,
                    songs: canonical.clone(),
                    total: tracks.len(),
                    replace_all: true,
                    first_screen: false,
                    finished: true,
                    presorted: false,
                    start_order,
                    start_reversed,
                    canonical: all_ok.then_some(canonical),
                    changed,
                })));
                return;
            }

            if tracks.is_empty() {
                let _ = jobs.send(Job::PlaylistBatch(Box::new(PlaylistBatch {
                    id,
                    generation,
                    info: slim,
                    songs: Vec::new(),
                    total: 0,
                    replace_all: true,
                    first_screen: !had_cached,
                    finished: true,
                    presorted: true,
                    start_order,
                    start_reversed,
                    canonical: Some(Vec::new()),
                    changed,
                })));
                return;
            }

            // Cold load: pre-sort when possible, fetch the first screen immediately,
            // then stream the rest through a sliding-window concurrent pool.
            let (planned, presorted) = playlist::plan_tracks(&tracks, &start_order, start_reversed);
            let total = planned.len();
            let first_len = total.min(playlist::FIRST_SCREEN);
            let first_slice = &planned[..first_len];
            let rest_slice = &planned[first_len..];

            let first_songs = match playlist::fetch_batch(&client, first_slice).await {
                Ok(songs) => songs,
                Err(message) => {
                    if had_cached {
                        let _ = jobs.send(Job::PlaylistLoadEnded { id, generation });
                    } else {
                        let _ = jobs.send(Job::PlaylistFailed { id, generation, message });
                    }
                    return;
                }
            };

            if rest_slice.is_empty() {
                let mut canonical = first_songs.clone();
                canonical.sort_by_key(|song| song.place);
                let canonical = renumbered(canonical);
                let _ = jobs.send(Job::PlaylistBatch(Box::new(PlaylistBatch {
                    id,
                    generation,
                    info: slim,
                    songs: first_songs,
                    total,
                    replace_all: true,
                    first_screen: !had_cached,
                    finished: true,
                    presorted,
                    start_order,
                    start_reversed,
                    canonical: Some(canonical),
                    changed,
                })));
                return;
            }

            let mut all_loaded = first_songs.clone();
            let _ = jobs.send(Job::PlaylistBatch(Box::new(PlaylistBatch {
                id,
                generation,
                info: slim.clone(),
                songs: first_songs,
                total,
                replace_all: true,
                first_screen: !had_cached,
                finished: false,
                presorted,
                start_order: start_order.clone(),
                start_reversed,
                canonical: None,
                changed,
            })));

            let chunks: Vec<Vec<playlist::TrackEntry>> = rest_slice.chunks(playlist::PAGE).map(|chunk| chunk.to_vec()).collect();
            let num_chunks = chunks.len();
            let mut slots: Vec<Option<Vec<Song>>> = vec![None; num_chunks];
            let mut next_spawn = 0usize;
            let mut next_commit = 0usize;
            let mut pending_emit: Vec<Song> = Vec::new();
            let mut any_failed = false;
            let mut set: tokio::task::JoinSet<(usize, Option<Vec<Song>>)> = tokio::task::JoinSet::new();

            while next_spawn < num_chunks && set.len() < playlist::CONCURRENCY {
                let idx = next_spawn;
                let chunk = chunks[idx].clone();
                let client = client.clone();
                next_spawn += 1;
                set.spawn(async move { (idx, playlist::fetch_batch(&client, &chunk).await.ok()) });
            }

            while let Some(joined) = set.join_next().await {
                match joined {
                    Ok((idx, Some(batch))) => slots[idx] = Some(batch),
                    Ok((idx, None)) => {
                        any_failed = true;
                        slots[idx] = Some(Vec::new());
                    }
                    Err(_) => {
                        any_failed = true;
                    }
                }
                if next_spawn < num_chunks {
                    let idx = next_spawn;
                    let chunk = chunks[idx].clone();
                    let client = client.clone();
                    next_spawn += 1;
                    set.spawn(async move { (idx, playlist::fetch_batch(&client, &chunk).await.ok()) });
                }
                while next_commit < num_chunks && slots[next_commit].is_some() {
                    let mut ready = slots[next_commit].take().unwrap_or_default();
                    all_loaded.extend(ready.iter().cloned());
                    pending_emit.append(&mut ready);
                    next_commit += 1;
                }
                if next_commit < num_chunks && pending_emit.len() >= playlist::PAGE {
                    let _ = jobs.send(Job::PlaylistBatch(Box::new(PlaylistBatch {
                        id,
                        generation,
                        info: slim.clone(),
                        songs: std::mem::take(&mut pending_emit),
                        total,
                        replace_all: false,
                        first_screen: false,
                        finished: false,
                        presorted,
                        start_order: start_order.clone(),
                        start_reversed,
                        canonical: None,
                        changed,
                    })));
                }
            }

            while next_commit < num_chunks {
                if let Some(mut ready) = slots[next_commit].take() {
                    all_loaded.extend(ready.iter().cloned());
                    pending_emit.append(&mut ready);
                }
                next_commit += 1;
            }

            let canonical = (!any_failed).then(|| {
                all_loaded.sort_by_key(|song| song.place);
                renumbered(all_loaded)
            });
            let _ = jobs.send(Job::PlaylistBatch(Box::new(PlaylistBatch {
                id,
                generation,
                info: slim,
                songs: pending_emit,
                total,
                replace_all: false,
                first_screen: false,
                finished: true,
                presorted,
                start_order,
                start_reversed,
                canonical,
                changed,
            })));
        }));
    }

    fn handle_playlist_batch(&mut self, batch: PlaylistBatch) {
        if batch.generation != self.open_generation {
            return;
        }
        if batch.finished {
            self.open_task = None;
            self.open_incomplete = None;
            self.opened_track_ids.clear();
            if let Some(canonical) = batch.canonical {
                let entry = playlist::CachedPlaylist {
                    changed: batch.changed,
                    info: batch.info.clone(),
                    songs: canonical,
                };
                self.kept.lock().unwrap_or_else(|e| e.into_inner()).insert((self.uid, batch.id), entry.clone());
                self.dirty_playlists.remove(&(self.uid, batch.id));
                let (uid, id) = (self.uid, batch.id);
                tokio::task::spawn_blocking(move || playlist::save_cache(uid, id, &entry));
            }
        }
        let still_open = self.shared.read(|s| s.opened.as_ref().is_some_and(|p| p.id == batch.id));
        if !still_open {
            return;
        }
        let added_for_queue = (!batch.first_screen && self.queue_list == batch.id).then(|| batch.songs.clone());
        let uid = self.uid;
        self.shared.update(|s| {
            show_opened_meta(s, batch.id, &batch.info, uid);
            let same_order = s.order == batch.start_order && s.order_reversed == batch.start_reversed;
            if batch.replace_all {
                let mut songs = batch.songs;
                if batch.finished {
                    if !(batch.presorted && same_order) {
                        arrange(&mut songs, &s.order, s.order_reversed);
                    } else {
                        number_songs(&mut songs, 0);
                    }
                } else if !same_order && matches!(s.order, SongOrder::Default | SongOrder::Added | SongOrder::Plays) {
                    arrange(&mut songs, &s.order, s.order_reversed);
                } else {
                    number_songs(&mut songs, 0);
                }
                s.opened_songs = songs;
            } else {
                let start = s.opened_songs.len();
                s.opened_songs.extend(batch.songs);
                if batch.finished && !(batch.presorted && same_order) {
                    let order = s.order.clone();
                    let reversed = s.order_reversed;
                    arrange(&mut s.opened_songs, &order, reversed);
                } else {
                    number_songs(&mut s.opened_songs[start..], start);
                }
            }
            s.opened_loading = false;
            s.opened_loaded = s.opened_songs.len() as i64;
            s.opened_total = if batch.finished {
                s.opened_songs.len() as i64
            } else {
                batch.total.max(s.opened_songs.len()) as i64
            };
            s.opened_more = !batch.finished;
            s.opened_has_current = opened_has_current_in(s, &self.opened_track_ids);
        });
        self.fulfill_pending_playlist_locate();
        if batch.first_screen {
            let _ = self.jobs.send(Job::Opened(batch.id));
        }
        if let Some(more) = added_for_queue {
            self.sync_playlist_queue(batch.id, more, batch.finished);
        }
    }

    /// Append newly streamed songs from the open playlist to the active queue
    /// when playback was started from that playlist before all batches finished.
    fn sync_playlist_queue(&mut self, id: i64, songs: Vec<Song>, finished: bool) {
        if self.in_fm() || self.room.is_some() {
            return;
        }
        if self.in_heart_mode() {
            if let Some((saved_queue, saved_list)) = &mut self.before_heart
                && *saved_list == id
            {
                let existing: std::collections::HashSet<i64> = saved_queue.iter().map(|s| s.id).collect();
                saved_queue.extend(songs.into_iter().filter(|s| !existing.contains(&s.id)));
            }
            return;
        }
        if self.queue_list != id || self.queue.is_empty() {
            return;
        }
        let existing: std::collections::HashSet<i64> = self.queue.iter().map(|s| s.id).collect();
        let old_len = self.queue.len();
        self.queue.extend(songs.into_iter().filter(|s| !existing.contains(&s.id)));
        let new_len = self.queue.len();
        if new_len > old_len {
            if self.shuffling() {
                self.shuffle.extend_after(old_len, new_len, self.at, self.play_next_count);
            }
            self.publish_queue();
        }
        if finished {
            self.resume.update(&self.queue, self.at, self.position, self.play_next_count);
        }
    }

    // MARK: Account

    fn publish_accounts(&self) {
        let list = self.accounts.to_protocol(self.uid);
        let count = list.len() as i64;
        self.shared.update(|s| {
            s.accounts = list;
            s.accounts_count = count;
        });
    }

    fn reset_account_session(&mut self) {
        self.cancel_open();
        self.open_incomplete = None;
        self.leave_room();
        self.uid = 0;
        self.account_sync_pending = false;
        self.playlists_pending = false;
        if self.listens_loaded || enji_kit::store::dir().join("listens.json").is_file() {
            self.listens_loaded = true;
            self.listens.forget();
        }
        if self.in_heart_mode() {
            self.set_mode(PlayMode::RepeatAll);
        }
        self.liked.clear();
        self.top_all.clear();
        self.top_week.clear();
        self.report_urls.clear();
        self.profile_gender = 0;
        self.profile_birthday = -1;
        self.profile_province = 110000;
        self.profile_city = 110101;
        self.album_sub_generation += 1;
        self.shared.update(|s| {
            s.member = false;
            s.current_liked = false;
            s.album_subscribed = false;
            s.album_sub_busy = false;
            s.profile = None;
            s.profile_edit_open = false;
            s.profile_gender = 0;
            s.account_busy = false;
            s.account_notice.clear();
            s.playlist_edit_open = false;
            s.playlist_edit_busy = false;
            s.playlist_edit_notice.clear();
            s.account_scroll_key.clear();
            s.listen_years.clear();
            s.has_listen_years = false;
            s.top_songs.clear();
            s.has_top_songs = false;
            s.medals.clear();
            s.has_medals = false;
            s.medal_count = 0;
            s.mine.clear();
            sort_playlists(s);
            s.collected_albums.clear();
            s.has_collected_albums = false;
        });
        self.sync_current_liked();
    }

    fn complete_sign_out(&mut self) {
        self.reset_account_session();
        store::forget_cookie();
        enji_kit::set_cookie(None);
        self.details.remove_kind(&Detail::Account);
        if self.base_is_default_library
            && !self
                .details
                .base
                .first()
                .is_some_and(|(kind, id)| *kind == Detail::Playlist && crate::playlists::is_local(*id))
        {
            self.base_is_default_library = false;
            self.default_library_bg_failed = None;
            self.details.base.clear();
        }
        self.shared.update(|s| {
            s.login = Login::Out;
            s.nickname.clear();
            s.avatar = MediaSource::new("");
        });
        self.sync_details();
        self.publish_accounts();
        self.sync_current_liked();
    }

    fn activate_stored_account(&mut self, account: accounts::StoredAccount, welcome: bool) {
        if let Err(e) = store::save_cookie(&account.cookie) {
            self.shared.fail(format!("无法保存登录状态：{e}"));
        }
        enji_kit::set_cookie(Some(account.cookie));
        self.adding_account = false;
        self.fm_on_start_due = false;
        self.reset_account_session();
        self.shared.update(|s| {
            s.login = Login::In;
            s.nickname = account.nickname;
            s.avatar = convert::cover(&account.avatar, 160);
        });
        self.publish_accounts();
        self.fetch_account(welcome);
    }

    fn update_profile(&self, nickname: String, signature: String, gender: i64) {
        if self.uid <= 0 {
            return;
        }
        let nickname = nickname.trim().to_string();
        if nickname.is_empty() {
            self.shared.update(|s| s.account_notice = "昵称不能为空".into());
            return;
        }
        let signature = signature.trim().to_string();
        let gender = match gender {
            1 | 2 => gender,
            _ => 0,
        };
        let (birthday, province, city) = (self.profile_birthday, self.profile_province, self.profile_city);
        self.shared.update(|s| {
            s.account_busy = true;
            s.account_notice.clear();
        });
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        tokio::spawn(async move {
            let query = enji_kit::query()
                .param("nickname", &nickname)
                .param("signature", &signature)
                .param("gender", &param(gender))
                .param("birthday", &param(birthday))
                .param("province", &param(province))
                .param("city", &param(city));
            let result = match client.user_update(&query).await {
                Ok(r) if r.body["code"].as_i64() == Some(200) => Ok((nickname, signature, gender)),
                Ok(r) => Err(accounts::api_error(&r.body, "保存资料失败")),
                Err(e) => Err(format!("保存资料失败：{e}")),
            };
            let _ = jobs.send(Job::ProfileUpdated(result));
        });
    }

    fn upload_avatar(&self, url: String) {
        if self.uid <= 0 {
            return;
        }
        self.shared.update(|s| {
            s.account_busy = true;
            s.account_notice = "正在上传头像…".into();
        });
        let (client, http, jobs) = (enji_kit::client(), self.http().clone(), self.jobs.clone());
        tokio::spawn(async move {
            let result: Result<bool, String> = async {
                let bytes = tokio::task::spawn_blocking(move || accounts::read_image_bytes(&url))
                    .await
                    .map_err(|_| "读取图片失败".to_string())??;
                let uploaded = accounts::upload_image_direct(&client, &http, bytes).await?;
                let res = client
                    .request(
                        "/api/user/avatar/upload/v1",
                        json!({ "imgid": uploaded.doc_id }),
                        enji_kit::default_request_option(),
                    )
                    .await
                    .map_err(|e| format!("更新头像失败：{e}"))?;
                if res.body["code"].as_i64() != Some(200) {
                    return Err(accounts::api_error(&res.body, "更新头像失败"));
                }
                Ok(uploaded.animated)
            }
            .await;
            let _ = jobs.send(Job::AvatarUploaded(result));
        });
    }

    fn update_playlist_info(&mut self, id: i64, name: String, description: String) {
        let (cur_id, cur_owned, cur_name, cur_desc) = self.shared.read(|s| {
            (
                s.opened.as_ref().map_or(0, |p| p.id),
                s.opened_owned,
                s.opened.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
                s.opened_description.clone(),
            )
        });
        let target_id = if id != 0 { id } else { cur_id };
        if target_id == 0 || (cur_id == target_id && !cur_owned) {
            return;
        }
        let name = name.trim().to_string();
        if name.is_empty() {
            self.shared.update(|s| s.playlist_edit_notice = "歌单名称不能为空".into());
            return;
        }
        let description = description.trim().to_string();
        let name_changed = name != cur_name;
        let desc_changed = description != cur_desc;
        if !name_changed && !desc_changed {
            self.shared.update(|s| s.playlist_edit_open = false);
            return;
        }
        if crate::playlists::is_local(target_id) {
            if self.local_playlists.update_info(target_id, name, description).is_some() {
                self.publish_local_playlists();
                self.refresh_opened_local_playlist(target_id);
                self.shared.update(|s| {
                    s.playlist_edit_busy = false;
                    s.playlist_edit_open = false;
                    s.playlist_edit_notice.clear();
                });
                self.shared.tell("歌单信息已更新");
            }
            return;
        }
        self.shared.update(|s| {
            s.playlist_edit_busy = true;
            s.playlist_edit_notice.clear();
        });
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        tokio::spawn(async move {
            let result: Result<(String, String), String> = async {
                let id_str = param(target_id);
                if name_changed {
                    let res = client
                        .playlist_name_update(&enji_kit::query().param("id", &id_str).param("name", &name))
                        .await
                        .map_err(|e| format!("修改歌单名称失败：{e}"))?;
                    if res.body["code"].as_i64() != Some(200) {
                        return Err(accounts::api_error(&res.body, "修改歌单名称失败"));
                    }
                }
                if desc_changed {
                    let res = client
                        .playlist_desc_update(&enji_kit::query().param("id", &id_str).param("desc", &description))
                        .await
                        .map_err(|e| format!("修改歌单简介失败：{e}"))?;
                    if res.body["code"].as_i64() != Some(200) {
                        return Err(accounts::api_error(&res.body, "修改歌单简介失败"));
                    }
                }
                Ok((name, description))
            }
            .await;
            let _ = jobs.send(Job::PlaylistInfoUpdated { id: target_id, result });
        });
    }

    fn upload_playlist_cover(&self, url: String) {
        let (id, owned) = self.shared.read(|s| (s.opened.as_ref().map_or(0, |p| p.id), s.opened_owned));
        if id == 0 || !owned {
            return;
        }
        if crate::playlists::is_local(id) {
            self.shared.update(|s| {
                s.playlist_edit_busy = true;
                s.playlist_edit_notice = "正在更新封面…".into();
            });
            let jobs = self.jobs.clone();
            tokio::spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let bytes = accounts::read_image_bytes(&url)?;
                    crate::playlists::save_cover_bytes(id, &bytes)
                })
                .await
                .unwrap_or_else(|_| Err("读取图片失败".to_string()));
                let _ = jobs.send(Job::LocalPlaylistCoverSaved { id, result });
            });
            return;
        }
        self.shared.update(|s| {
            s.playlist_edit_busy = true;
            s.playlist_edit_notice = "正在上传封面…".into();
        });
        let (client, http, jobs) = (enji_kit::client(), self.http().clone(), self.jobs.clone());
        tokio::spawn(async move {
            let result: Result<bool, String> = async {
                let bytes = tokio::task::spawn_blocking(move || accounts::read_image_bytes(&url))
                    .await
                    .map_err(|_| "读取图片失败".to_string())??;
                let uploaded = accounts::upload_image_direct(&client, &http, bytes).await?;
                let id_str = param(id);
                let res = client
                    .playlist_cover_update(&enji_kit::query().param("id", &id_str).param("coverImgId", &uploaded.doc_id))
                    .await
                    .map_err(|e| format!("更新歌单封面失败：{e}"))?;
                if res.body["code"].as_i64() != Some(200) {
                    return Err(accounts::api_error(&res.body, "更新歌单封面失败"));
                }
                Ok(uploaded.animated)
            }
            .await;
            let _ = jobs.send(Job::PlaylistCoverUploaded { id, result });
        });
    }

    /// A new QR code to sign in with, scanned in the NetEase app, and the
    /// wait for it to be.
    fn show_code(&mut self) {
        if let Some(task) = self.signing_in.take() {
            task.abort();
        }
        let client = enji_kit::client();
        let shared = self.shared.clone();
        let jobs = self.jobs.clone();
        let restore_online = self.adding_account && self.uid > 0;
        shared.update(|s| {
            s.login = Login::Loading;
            s.code_saved = false;
            s.save_error.clear();
            s.scanner.clear();
            s.scanner_avatar = MediaSource::new("");
        });
        self.signing_in = Some(tokio::spawn(async move {
            let key = match client.login_qr_key(&enji_kit::query()).await {
                Ok(r) => r.body["unikey"].as_str().or(r.body["data"]["unikey"].as_str()).map(str::to_string),
                Err(_) => None,
            };
            let url = match &key {
                Some(key) => match client.login_qr_create(&enji_kit::query().param("key", key)).await {
                    Ok(r) => r.body["data"]["qrurl"].as_str().map(str::to_string),
                    Err(_) => None,
                },
                None => None,
            };
            let serial = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            let (Some(key), Some(picture)) = (key, url.and_then(|url| store::qr_png(&url, serial).ok())) else {
                shared.update(|s| s.login = if restore_online { Login::In } else { Login::Out });
                return shared.fail("拿不到登录二维码，检查一下网络");
            };
            shared.update(|s| {
                s.qr = MediaSource::file(&picture);
                s.login = Login::Waiting;
            });
            // NetEase lets a code live about two minutes.
            for _ in 0..90 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let Ok(r) = client.login_qr_check(&enji_kit::query().param("key", &key)).await else {
                    continue;
                };
                match r.body["code"].as_i64().unwrap_or(r.status) {
                    802 => shared.update(|s| {
                        s.login = Login::Scanned;
                        s.scanner = r.body["nickname"].as_str().unwrap_or("").to_string();
                        s.scanner_avatar = convert::cover(r.body["avatarUrl"].as_str().unwrap_or(""), 160);
                    }),
                    803 => {
                        let cookie = cookie_of(&r.cookie);
                        if cookie.contains("MUSIC_U=") {
                            let _ = jobs.send(Job::SignedIn(cookie));
                        } else {
                            shared.update(|s| s.login = Login::Expired);
                            shared.fail("没拿到登录凭据，刷新二维码再试一次");
                        }
                        return;
                    }
                    800 => return shared.update(|s| s.login = Login::Expired),
                    _ => {}
                }
            }
            shared.update(|s| s.login = Login::Expired);
        }));
    }

    /// Save the sign-in code to the phone's photos, for the NetEase app on
    /// it to scan from the album.
    fn save_code(&self) {
        let Some(code) = store::qr_file() else { return };
        let shared = self.shared.clone();
        // Said in the sheet: a notice would show under it.
        tokio::task::spawn_blocking(move || {
            let saved = bern::platform::save_image(&code);
            shared.update(|s| match saved {
                Ok(()) => {
                    s.code_saved = true;
                    s.save_error.clear();
                }
                Err(e) if e.code == "refused" => s.save_error = "没有相册权限：在系统设置里允许 Enji 添加照片".into(),
                Err(e) => s.save_error = format!("没能存到相册：{}", e.message),
            });
        });
    }

    /// The signed-in account; `welcome` it when it has just signed in.
    fn fetch_account(&self, welcome: bool) {
        let client = enji_kit::client();
        let shared = self.shared.clone();
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let status = client.login_status(&enji_kit::query()).await;
            // NetEase sends the profile at the top; the Node server's copy of this
            // call wraps it in `data`.
            let profile = status
                .as_ref()
                .map(|r| match &r.body["profile"] {
                    Value::Null => r.body["data"]["profile"].clone(),
                    profile => profile.clone(),
                })
                .unwrap_or(Value::Null);
            let uid = profile["userId"].as_i64().unwrap_or(0);
            if uid == 0 {
                shared.update(|s| {
                    s.login = Login::Out;
                    s.member = false;
                });
                if status.is_ok() {
                    store::forget_cookie();
                    enji_kit::set_cookie(None);
                    shared.fail("登录已过期，重新登录");
                    let _ = jobs.send(Job::AccountExpired);
                }
                return;
            }
            let account = status
                .as_ref()
                .map(|r| match &r.body["account"] {
                    Value::Null => r.body["data"]["account"].clone(),
                    account => account.clone(),
                })
                .unwrap_or(Value::Null);
            let member = profile["vipType"]
                .as_i64()
                .or_else(|| account["vipType"].as_i64())
                .unwrap_or(0)
                > 0;
            let nickname = profile["nickname"].as_str().unwrap_or("").to_string();
            let raw_avatar = profile["avatarUrl"].as_str().unwrap_or("").to_string();
            shared.update(|s| {
                s.login = Login::In;
                s.nickname = nickname.clone();
                s.avatar = convert::cover(&raw_avatar, 160);
                s.member = member;
            });
            if welcome {
                shared.tell(format!("欢迎回来，{nickname}"));
            }
            let _ = jobs.send(Job::Account {
                uid,
                nickname,
                avatar: raw_avatar,
                cookie: store::cookie(),
            });
        });
    }

    // MARK: Playback

    /// The song left last time, paused where it was, with its queue.
    fn open_left(&mut self) {
        let Some(left) = resume::load() else { return };
        self.shared.update(|s| s.fm = false);
        self.fm_waiting = false;
        self.queue = left.songs;
        self.play_next_count = left.play_next_count;
        self.shuffle.clear();
        self.at = left.at.min(self.queue.len().saturating_sub(1));
        if self.shuffling() && self.queue.len() > 1 {
            self.shuffle.generate(self.queue.len(), self.at);
        }
        if self.in_heart_mode() && self.queue.iter().any(|song| song.id > 0) {
            self.heart_filled = true;
        }
        let Some(song) = self.queue.get(self.at).cloned().map(crate::covers::localized) else { return };
        self.paused = true;
        self.resume.restore(&self.queue, self.play_next_count);
        let liked = self.is_song_liked(&song);
        self.shared.update(|s| {
            s.current = Some(song.clone());
            s.current_id = song.id;
            downloads_changed(s);
            s.current_liked = liked;
            s.queue_at = self.at as i64;
            s.total = song.duration.clone();
        });
        self.sync_opened_current();
        self.show_left(left.position, false);
        self.publish_queue();
        let lyrics_visible = self.shared.read(|s| s.desktop_lyrics)
            || !self.enabled_plugins.is_empty();
        if lyrics_visible {
            self.left_lyrics_pending = false;
            self.left_lyrics(&song);
        } else {
            self.left_lyrics_pending = true;
        }
        self.left_panel_pending = true;
    }

    /// The song left last time stands at `position`, for when it plays.
    fn show_left(&mut self, position: f64, save: bool) {
        self.left_at = Some(position);
        self.position = position;
        if save {
            self.resume.place(self.at, position);
        }
        self.show_position(position, None, false, true);
    }

    /// The lyrics of the song left last time, before it plays.
    fn left_lyrics(&self, song: &Song) {
        if !song.file.is_empty() {
            let token = self.token;
            let name = bern::files::name(&song.file).unwrap_or_default();
            let lines = local::lyrics(&song.file, &name, None);
            let _ = self.jobs.send(Job::LocalInfo { token, lines, cover: String::new() });
        } else if self.shared.read(|s| s.netease) {
            self.lyrics_of(song.id);
        }
    }

    fn start(&mut self, index: usize) {
        if index >= self.queue.len() {
            return;
        }
        let index = if self.following {
            self.play_next_count = 0;
            index
        } else {
            up_next::select(&mut self.queue, &mut self.shuffle.order, self.at, index, &mut self.play_next_count)
        };
        // Ensure local library copies are indexed before resolving playback so
        // downloaded tracks play from their local files even after a lazy start.
        self.ensure_library(false);
        // Its covers from this device when they were fetched ahead.
        let mut song = crate::covers::localized(self.queue[index].clone());
        enji_kit::copies::dress(&mut song);
        self.queue[index] = song.clone();
        if song.id > 0 {
            self.ensure_online();
        }
        self.finish_listening(false);
        self.begin_listening(&song);
        self.room_song_ended = None;
        self.at = index;
        self.position = 0.0;
        self.seeking = None;
        self.paused = false;
        self.left_at = None;
        self.left_lyrics_pending = false;
        self.left_panel_pending = false;
        self.start_at = None;
        self.now_playing_active = true;
        self.resume.update(&self.queue, index, 0.0, self.play_next_count);
        // More to come before the heart mode runs out.
        if song.id > 0 && index + 3 >= self.queue.len() && self.in_heart_mode() {
            self.ask_heart(song.id);
        }
        if index + 2 >= self.queue.len() && self.in_fm() {
            self.ask_fm();
        }
        self.token += 1;
        self.normalization.reset_track();
        self.lines.clear();
        self.audio.stop();
        if let Some(stream) = self.stream.take() {
            stream.cancel();
        }
        if let Some(reader) = self.local_reader.take() {
            reader.stream.cancel();
        }
        self.comments_for = 0;
        self.comments_page = 0;
        self.details_for = 0;
        self.comments_generation += 1;
        self.details_generation += 1;
        let quality = self.shared.read(|s| s.quality.clone());
        let liked = self.is_song_liked(&song);
        self.shared.update(|s| {
            // Only songs on NetEase have comments and details.
            if song.id < 0 {
                s.panel = Panel::Lyrics;
            }
            s.current = Some(song.clone());
            s.current_id = song.id;
            downloads_changed(s);
            s.current_liked = liked;
            s.queue_at = index as i64;
            s.comments.clear();
            s.comments_total = 0;
            s.comments_more = false;
            s.comments_loading = false;
            s.details = None;
            s.details_loading = false;
            s.preview = false;
            s.playing = false;
            s.buffering = true;
            s.total = song.duration.clone();
            s.lyrics.clear();
            s.lyrics_near.clear();
            s.has_lyrics = false;
            s.line = 0;
            s.scroll_to = 0;
            s.scroll_tick += 1;
            s.browsing = false;
            s.format.clear();
            sung(s);
        });
        self.sync_opened_current();
        self.shared.live(|live| {
            live.progress = 0.0;
            live.elapsed = "0:00".into();
            live.lit = -1.0;
        });
        // Publish both the new play token and its current queue position together.
        self.publish_queue();
        self.tell_lyrics();
        self.show_now_playing(Some(0.0));
        self.desktop_lyrics();
        self.speaker_lyrics();
        self.greet_plugins();
        self.fetch_now_artwork(&song);
        self.load_panel();
        if !song.file.is_empty() {
            return self.start_local(song, quality);
        }
        self.start_online(song, quality);
    }

    fn start_online(&mut self, song: Song, quality: Quality) {
        let (client, http, jobs, token) = (enji_kit::client(), self.http().clone(), self.jobs.clone(), self.token);
        if !self.shared.read(|s| s.netease) {
            let _ = jobs.send(Job::Failed { token, message: "网易云音乐已在设置中关闭".into() });
            return;
        }
        if matches!(quality, Quality::Vivid) && !audio::av3a::is_ready() {
            let _ = jobs.send(Job::Failed { token, message: audio::av3a::unavailable_reason() });
            return;
        }
        let by_word = self.shared.read(|s| s.word_lyrics);
        tokio::spawn(async move {
            let id = param(song.id);
            let address = async {
                let r = song_url(&client, &song.name, &id, level(quality)).await?;
                let data = &r.body["data"][0];
                let url = data["url"]
                    .as_str()
                    .filter(|url| !url.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| format!("《{}》暂时不能播放", song.name))?;
                let preview = !data["freeTrialInfo"].is_null();
                // The service's gain/peak have no verified reference or units. Identify
                // the actual encode, then measure it; never treat a song id as a master.
                let key = loudness::online_key(song.id, data);
                let fallback_key = loudness::online_fallback_key(song.id, data);
                let _ = jobs.send(Job::SourcePrepared {
                    token,
                    level: SourceLevel::new(key.clone(), None, preview).with_fallback(fallback_key.clone()),
                });
                Ok::<_, String>((url, preview, streamed(data), key, fallback_key, song_cache::served(song.id, data)))
            };
            let lyric_query = enji_kit::query().param("id", &id);
            let lyric = client.lyric_new(&lyric_query);
            let (address, lyric) = tokio::join!(address, lyric);
            let lines = lyric.map(|r| lyrics::of_answer(&r.body, by_word)).unwrap_or_default();
            let (url, preview, format, key, fallback_key, cached) = match address {
                Ok(found) => found,
                Err(message) => {
                    let _ = jobs.send(Job::Failed { token, message });
                    return;
                }
            };
            // A song at the level the service would serve now that is already
            // kept plays from disk without fetching its address at all. A
            // preview is never answered from the cache. The level is the one
            // actually served, never the one asked for.
            if !preview
                && let Some(served) = &cached
                && let Some(stream) = song_cache::Cache::global().lookup(song.id, &served.level, &served.kind, served.size)
            {
                let _ = jobs.send(Job::Ready { token, stream: stream.clone(), preview: false, lines, format });
                let _ = jobs.send(Job::SourceComplete { token, stream });
                return;
            }
            let mut response = match http.get(&url).send().await.and_then(|r| r.error_for_status()) {
                Ok(response) => response,
                Err(e) => {
                    let _ = jobs.send(Job::Failed { token, message: format!("下载《{}》失败：{e}", song.name) });
                    return;
                }
            };
            // It plays from the first bytes on; the rest follows.
            let whole = !preview && normalization::is_whole_response(&response);
            if !whole && !preview {
                let _ = jobs.send(Job::SourcePrepared { token, level: SourceLevel::partial() });
            } else if whole && key.is_none()
                && let Some(key) = normalization::etag_key(song.id, &response)
            {
                let _ = jobs.send(Job::SourcePrepared {
                    token,
                    level: SourceLevel::new(Some(key), None, false).with_fallback(fallback_key.clone()),
                });
            }
            let total = normalization::response_length(&response);
            // A full answer is kept once every byte has arrived; a preview or
            // a partial answer keeps nothing, and a failed download drops its
            // temporary data file with `pending`.
            let (stream, mut pending) = match (!preview && whole)
                .then_some(cached.as_ref())
                .flatten()
                .and_then(|served| song_cache::Cache::global().begin(song.id, served, total))
            {
                Some((stream, pending)) => (stream, Some(pending)),
                None => (Stream::new(total), None),
            };
            let _ = jobs.send(Job::Ready { token, stream: stream.clone(), preview, lines, format });
            loop {
                match response.chunk().await {
                    Ok(Some(chunk)) if !stream.cancelled() => stream.push(&chunk),
                    Ok(Some(_)) => return,
                    Ok(None) => {
                        stream.finish();
                        if whole {
                            let _ = jobs.send(Job::SourceComplete { token, stream: stream.clone() });
                        }
                        if let Some(pending) = pending.take()
                            && stream.is_complete()
                        {
                            pending.commit();
                        }
                        break;
                    }
                    Err(_) => {
                        stream.fail();
                        let _ = jobs.send(Job::SourceIncomplete { token });
                        break;
                    }
                }
            }
        });
    }

    /// A song from a local folder: read from its file, with the lyrics that
    /// come with it, or else those of the same song on NetEase.
    fn start_local(&mut self, mut song: Song, quality: Quality) {
        let (jobs, token) = (self.jobs.clone(), self.token);
        let file = match local::open_audio(&song.file) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let missing_url = song.file.clone();
                self.prune_missing_local(&missing_url);
                song.file.clear();
                song.downloaded = false;
                enji_kit::copies::dress(&mut song);
                if song.file == missing_url {
                    song.file.clear();
                    song.downloaded = false;
                }
                if let Some(queued) = self.queue.get_mut(self.at)
                    && queued.file == missing_url
                {
                    *queued = song.clone();
                }
                self.shared.update(|s| {
                    if let Some(current) = s.current.as_mut()
                        && current.file == missing_url
                    {
                        current.file = song.file.clone();
                        current.downloaded = song.downloaded;
                    }
                    downloads_changed(s);
                });
                self.publish_queue();
                if !song.file.is_empty() {
                    match local::open_audio(&song.file) {
                        Ok(file) => file,
                        Err(err) => {
                            if song.id > 0 && self.shared.read(|s| s.netease) {
                                return self.start_online(song, quality);
                            }
                            let _ = jobs.send(Job::Failed { token, message: format!("打不开《{}》：{err}", song.name) });
                            return;
                        }
                    }
                } else if song.id > 0 && self.shared.read(|s| s.netease) {
                    return self.start_online(song, quality);
                } else {
                    let _ = jobs.send(Job::Failed { token, message: format!("打不开《{}》：{e}", song.name) });
                    return;
                }
            }
            Err(e) => {
                let _ = jobs.send(Job::Failed { token, message: format!("打不开《{}》：{e}", song.name) });
                return;
            }
        };
        // Its name says what kind of file it is; a file no longer in the
        // library is asked for its name.
        let track = self.library.tracks.iter().find(|track| track.url == song.file);
        let name = track.map(|track| track.name.clone()).or_else(|| bern::files::name(&song.file)).unwrap_or_default();
        let lines = local::lyrics(&song.file, &name, track.and_then(|track| track.lyrics.as_deref()));
        let scanned = track.cloned();
        let inspect_loudness = self.shared.read(|s| s.loudness_enabled);
        let source_url = song.file.clone();
        {
            let (jobs, url, name) = (jobs.clone(), song.file.clone(), name.clone());
            tokio::task::spawn_blocking(move || {
                let _ = jobs.send(Job::Format { token, format: local::format(&url, &name) });
            });
        }
        // The full picture, which lists show small, is taken from the file.
        if song.cover.url.starts_with("file:") {
            let (jobs, url, name) = (jobs.clone(), song.file.clone(), name.clone());
            tokio::task::spawn_blocking(move || {
                if let Some(path) = local::artwork(&url, &name) {
                    let _ = jobs.send(Job::Artwork { token, path });
                }
            });
        }
        // Native filesystem files stream directly from disk via `Stream::from_local`
        // without copying the whole file into memory; non-native document providers
        // (such as Android SAF URIs) spool into a temporary stream-cache file on disk.
        let native_path = bern::files::file_path(&song.file);
        let stream = match &native_path {
            Some(path) => Stream::from_local(path.clone(), file.len()),
            None => Stream::new(Some(file.len()).filter(|&len| len > 0)),
        };
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        self.stream = Some(stream.clone());
        self.local_reader = Some(LocalReader {
            url: song.file.clone(),
            stream: stream.clone(),
            done: done.clone(),
        });
        let (online, netease) = self.shared.read(|s| (s.online_info, s.netease));
        if online && netease && song.id > 0 && lines.is_empty() {
            self.lyrics_of(song.id);
        } else if online && netease && song.id < 0 && (lines.is_empty() || song.cover.url.is_empty()) {
            self.look_up(song.clone(), lines.is_empty());
        }
        let task = LocalReadTask {
            done,
            file,
            inspect_loudness,
            scanned,
            source_url,
            name,
            jobs,
            token,
            native_path,
            stream,
            lines,
        };
        let mut pending = Some(task);
        if let Some(tx) = &self.local_reader_tx
            && let Err(err) = tx.send(pending.take().unwrap())
        {
            pending = Some(err.0);
            self.local_reader_tx = None;
        }
        if let Some(task) = pending {
            if let Some(tx) = spawn_local_reader_worker() {
                if let Err(err) = tx.send(task) {
                    let _done = DoneGuard(err.0.done);
                    let _ = err.0.jobs.send(Job::Failed {
                        token: err.0.token,
                        message: format!("本地音频读取线程不可用，无法播放《{}》", err.0.name),
                    });
                } else {
                    self.local_reader_tx = Some(tx);
                }
            } else {
                let _done = DoneGuard(task.done);
                let _ = task.jobs.send(Job::Failed {
                    token: task.token,
                    message: format!("无法启动本地音频读取线程来播放《{}》", task.name),
                });
            }
        }
    }

    /// The lyrics of the NetEase song `id`, for its local copy.
    fn lyrics_of(&self, id: i64) {
        let (client, jobs, token) = (enji_kit::client(), self.jobs.clone(), self.token);
        let by_word = self.shared.read(|s| s.word_lyrics);
        tokio::spawn(async move {
            if let Ok(r) = client.lyric_new(&enji_kit::query().param("id", &param(id))).await {
                let lines = lyrics::of_answer(&r.body, by_word);
                let _ = jobs.send(Job::LocalInfo { token, lines, cover: String::new() });
            }
        });
    }

    /// The same song on NetEase, found by name and length, for the lyrics
    /// and cover a local file lacks.
    fn look_up(&self, song: Song, want_lyrics: bool) {
        let (client, jobs, token) = (enji_kit::client(), self.jobs.clone(), self.token);
        let by_word = self.shared.read(|s| s.word_lyrics);
        tokio::spawn(async move {
            let words = format!("{} {}", song.name, song.artists);
            let query = enji_kit::query().param("keywords", words.trim()).param("type", "1").param("limit", "8");
            let Ok(r) = client.cloudsearch(&query).await else { return };
            let found = r.body["result"]["songs"].as_array().cloned().unwrap_or_default();
            let near = |one: &&Value| {
                let seconds = one["dt"].as_f64().unwrap_or(0.0) / 1000.0;
                song.seconds <= 0.0 || (seconds - song.seconds).abs() < 3.0
            };
            let same_name = |one: &&Value| one["name"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(&song.name));
            let Some(best) = found.iter().find(|one| near(one) && same_name(one)).or_else(|| found.iter().find(near)) else {
                return;
            };
            let cover = if song.cover.url.is_empty() {
                best["al"]["picUrl"].as_str().unwrap_or("").to_string()
            } else {
                String::new()
            };
            let mut lines = Vec::new();
            if want_lyrics {
                if let Some(id) = best["id"].as_i64() {
                    if let Ok(r) = client.lyric_new(&enji_kit::query().param("id", &param(id))).await {
                        lines = lyrics::of_answer(&r.body, by_word);
                    }
                }
            }
            let _ = jobs.send(Job::LocalInfo { token, lines, cover });
        });
    }

    /// The song after the playing one, or before it, as the play mode has
    /// it; a song put to play next comes first, and a song that ended
    /// (`by_itself`) under repeat one plays again. Shuffling is Misuzu
    /// Music's: along the shuffled order, shuffled anew once through.
    fn advance(&mut self, forward: bool, by_itself: bool) {
        let count = self.queue.len();
        if count == 0 {
            return;
        }
        let roaming = self.in_fm();
        // Roaming goes from song to song, unless repeat one is on.
        let mode = if roaming {
            match self.shared.read(|s| s.mode.clone()) {
                PlayMode::RepeatOne => PlayMode::RepeatOne,
                _ => PlayMode::RepeatAll,
            }
        } else {
            self.shared.read(|s| s.mode.clone())
        };
        if forward && self.play_next_count > 0 {
            let index = self.at + 1;
            if mode == PlayMode::Shuffle && count > 1 {
                self.shuffle.position = self.shuffle.place_next(count, self.at, index);
            }
            return self.start(index);
        }
        if by_itself && mode == PlayMode::RepeatOne {
            return self.start(self.at);
        }
        if roaming && forward && self.at + 1 >= count {
            self.fm_waiting = true;
            return self.ask_fm();
        }
        let next = match (mode, forward) {
            (PlayMode::Shuffle, true) => self.shuffle.next(count, self.at),
            (PlayMode::Shuffle, false) => self.shuffle.previous(count, self.at),
            (_, true) => (self.at + 1) % count,
            (_, false) => up_next::previous(count, self.at, self.play_next_count),
        };
        self.start(next);
    }

    // MARK: Word by word

    /// How much of line `line` is lit at `at`, as the state tells it.
    /// Zero while the line `line` lights up word by word, else below zero.
    fn lit_of(&self, line: i64) -> f64 {
        let on = self.shared.read(|s| s.word_lyrics);
        let timed = self.lines.get(line as usize).is_some_and(|line| !line.words.is_empty());
        if on && timed { 0.0 } else { -1.0 }
    }

    /// What shows the words moves them by itself along their route, on a
    /// clock of its own: this only tells it when the song's place leaves
    /// that clock, as when it stops, starts or jumps.
    fn word_tick(&mut self) {
        if self.left_at.is_some() {
            return;
        }
        let (position, playing) = (self.audio.position(), self.audio.playing());
        if let Some((target, at)) = self.seeking
            && (position - target).abs() > SEEK_ARRIVED
            && at.elapsed() < SEEK_WAIT
        {
            return;
        }
        let (line, desktop) = self.shared.read(|s| (s.line, s.desktop_lyrics));
        let now = unix_seconds();
        let lit = self.lit_of(line);
        let (was, clock, since) = enji_kit::live::read(|live| (live.lit, live.clock, live.since));
        let shows = if since > 0.0 { clock + now - since } else { clock };
        let left = playing != (since > 0.0) || (shows - position).abs() > CLOCK_SLACK;
        if lit == was && !left {
            return;
        }
        self.shared.live(|live| {
            live.lit = lit;
            if left {
                live.clock = position;
                live.since = if playing { now } else { 0.0 };
            }
        });
        if desktop {
            self.show_desktop_lyrics();
        }
    }

    // MARK: Roaming

    fn in_fm(&self) -> bool {
        self.shared.read(|s| s.fm)
    }

    /// Songs NetEase picks for the account in place of the queue.
    fn start_fm(&mut self) {
        if self.uid == 0 {
            return self.shared.fail("登录后才能使用私人漫游");
        }
        self.fm_starting = true;
        self.ask_fm();
    }

    /// NetEase sends a few at a time, and only their ids are read: these
    /// songs come in the older shape, with less about them than a song's
    /// details have.
    fn ask_fm(&mut self) {
        if self.fm_asking {
            return;
        }
        self.fm_asking = true;
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        tokio::spawn(async move {
            let picked = client.personal_fm(&enji_kit::query()).await.map(|r| r.body).unwrap_or_default();
            let ids: Vec<i64> = picked["data"].as_array().into_iter().flatten().filter_map(|song| song["id"].as_i64()).collect();
            let _ = jobs.send(Job::FmSongs(songs_of(&client, &ids).await));
        });
    }

    fn fm_songs(&mut self, songs: Vec<Song>) {
        self.fm_asking = false;
        let songs = songs.into_iter().filter(|song| !song.unavailable);
        if std::mem::take(&mut self.fm_starting) {
            let songs: Vec<Song> = songs.collect();
            if songs.is_empty() {
                return self.shared.fail("私人漫游暂时没有可播放的歌曲");
            }
            if self.shared.read(|s| s.mode != PlayMode::RepeatAll) {
                self.set_mode(PlayMode::RepeatAll);
            }
            self.queue_list = 0;
            self.set_queue(songs, 0);
            self.shared.update(|s| s.fm = true);
            return self.start(0);
        }
        if !self.in_fm() {
            return;
        }
        let played: std::collections::HashSet<i64> = self.queue.iter().map(|song| song.id).collect();
        self.queue.extend(songs.filter(|song| !played.contains(&song.id)));
        self.publish_queue();
        if std::mem::take(&mut self.fm_waiting) && self.at + 1 < self.queue.len() {
            self.start(self.at + 1);
        }
    }

    /// NetEase hears that the playing roaming track is not wanted, removes
    /// its red heart if liked, and moves on to the next one.
    fn fm_dislike(&mut self) {
        if !self.in_fm() {
            return;
        }
        self.dislike_current();
    }

    /// Mark any currently playing NetEase song as disliked (`/weapi/radio/trash/add`),
    /// remove its red heart if liked, and move to the next track (removing it from
    /// a regular queue, or stopping playback when it was the only track).
    fn dislike_current(&mut self) {
        let (netease, signed_in) = self.shared.read(|s| (s.netease, s.login == Login::In));
        if !netease {
            return self.shared.fail("网易云音乐已在设置中关闭");
        }
        if self.uid == 0 || !signed_in {
            return self.shared.fail("登录后才能标为不喜欢");
        }
        self.ensure_online();
        let Some(song) = self.queue.get(self.at).cloned() else { return };
        if song.id <= 0 {
            return self.shared.fail("本地歌曲不支持标为不喜欢");
        }
        if self.liked.contains(&song.id) {
            self.set_like(Some(false));
        }
        let query = enji_kit::query().param("id", &param(song.id)).param("time", &param(self.position as i64));
        let (client, shared) = (enji_kit::client(), self.shared.clone());
        tokio::spawn(async move {
            let ok = match client.fm_trash(&query).await {
                Ok(r) => r.body["code"].as_i64() == Some(200),
                Err(_) => false,
            };
            if ok {
                shared.tell("已标为不喜欢");
            } else {
                shared.fail("标为不喜欢没有成功");
            }
        });
        if self.in_fm() {
            self.advance(true, false);
        } else {
            self.remove_current_and_advance();
        }
    }

    /// Remove the currently playing track from a non-FM queue and move to the
    /// next track, or stop and clear playback when the queue becomes empty.
    fn remove_current_and_advance(&mut self) {
        let shuffling = self.shuffling();
        let Some(next) = remove_current_from_queue(
            &mut self.queue,
            self.at,
            &mut self.play_next_count,
            shuffling,
            &mut self.shuffle,
        ) else {
            self.finish_listening(false);
            self.token += 1;
            self.audio.stop();
            if let Some(stream) = self.stream.take() {
                stream.cancel();
            }
            if let Some(reader) = self.local_reader.take() {
                reader.stream.cancel();
            }
            self.seeking = None;
            self.normalization.reset_track();
            self.clear_playback();
            return;
        };
        // Keep `self.at` aligned with `next` before `start(next)` so
        // `up_next::select` preserves any remaining pending Play Next items.
        self.at = next;
        self.start(next);
    }

    // MARK: The heart mode

    fn in_heart_mode(&self) -> bool {
        self.shared.read(|s| s.mode == PlayMode::Heart)
    }

    /// It needs the switch in the settings and an account to pick for.
    fn can_heart(&self) -> bool {
        self.uid > 0 && self.shared.read(|s| s.netease && s.heart_mode)
    }

    /// The playlist NetEase picks heart-mode recommendations from: the
    /// account's liked songs, or the first of its playlists.
    fn heart_pid(&self) -> i64 {
        self.shared.read(|s| {
            s.liked_list
                .as_ref()
                .filter(|list| list.id > 0)
                .or_else(|| s.mine.iter().find(|list| list.id > 0))
                .map_or(0, |list| list.id)
        })
    }

    /// Play on as `mode` has it from the playing song.
    fn set_mode(&mut self, mode: PlayMode) {
        let was_heart = self.in_heart_mode();
        let (shuffling, heart) = (mode == PlayMode::Shuffle, mode == PlayMode::Heart);
        self.shared.update(|s| {
            s.mode = mode;
            save_settings(s);
        });
        if !heart {
            self.heart_pending = None;
        }
        if was_heart && !heart {
            self.heart_filled = false;
            self.leave_heart();
        }
        if shuffling && self.queue.len() > 1 {
            self.shuffle.generate(self.queue.len(), self.at);
        }
        self.publish_queue();
        self.tell_playback();
        if heart {
            self.enter_heart();
        }
    }

    /// Go on from the playing song with what NetEase picks after it, or
    /// from the first song of the queue that is on NetEase.
    fn enter_heart(&mut self) {
        self.ensure_playlists();
        let seed = self.queue.get(self.at).into_iter().chain(&self.queue).find(|song| song.id > 0).map(|song| song.id);
        let Some(seed) = seed else {
            self.shared.fail("先播放一首网易云音乐的歌");
            return self.set_mode(PlayMode::RepeatAll);
        };
        if self.before_heart.is_none() {
            self.before_heart = Some((self.queue.clone(), self.queue_list));
        }
        self.heart_filled = false;
        self.ask_heart(seed);
    }

    /// Ask NetEase what goes well after `seed`: it picks from around the
    /// account's liked songs, the first of its playlists, and no other list.
    fn ask_heart(&mut self, seed: i64) {
        let list = self.heart_pid();
        if list == 0 {
            self.heart_pending = Some(seed);
            return;
        }
        if self.heart_asking {
            return;
        }
        self.heart_pending = None;
        self.heart_asking = true;
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        tokio::spawn(async move {
            let query = enji_kit::query().param("id", &param(seed)).param("pid", &param(list)).param("sid", &param(seed)).param("count", "1");
            let picked = client.playmode_intelligence_list(&query).await.map(|r| r.body).unwrap_or_default();
            let songs: Vec<Song> = picked["data"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(i, one)| convert::song(&one["songInfo"], i, Some(&one["songInfo"]["privilege"])))
                .filter(|song| song.id > 0 && !song.unavailable)
                .collect();
            let _ = jobs.send(Job::HeartSongs(songs));
        });
    }

    /// What NetEase picked follows the playing song.
    fn heart_songs(&mut self, songs: Vec<Song>) {
        self.heart_asking = false;
        if !self.in_heart_mode() {
            return;
        }
        if songs.is_empty() {
            // Once under way it goes on with the songs it has.
            if !self.heart_filled {
                self.shared.fail("心动模式暂时没有可播放的歌曲");
                self.set_mode(PlayMode::RepeatAll);
            }
            return;
        }
        self.heart_filled = true;
        self.queue.truncate(self.at + 1 + self.play_next_count);
        let played: std::collections::HashSet<i64> = self.queue.iter().map(|song| song.id).collect();
        self.queue.extend(songs.into_iter().filter(|song| !played.contains(&song.id)));
        self.queue_edited();
    }

    /// Back to the list played before the heart mode, at the playing song.
    fn leave_heart(&mut self) {
        let Some((mut queue, list)) = self.before_heart.take() else { return };
        let playing = self.queue.get(self.at).cloned();
        let at = match playing {
            Some(song) => queue.iter().position(|one| one.id == song.id).unwrap_or_else(|| {
                queue.insert(0, song);
                0
            }),
            None => 0,
        };
        self.queue = queue;
        self.at = at;
        self.queue_list = list;
        self.play_next_count = 0;
        self.resume.update(&self.queue, self.at, self.position, self.play_next_count);
    }

    /// Project `position` onto the live progress bar, elapsed clock, and lyric
    /// line. When `sync_clock` is true (such as an explicit seek), refresh the
    /// word-lyric anchor even if the lyric line index did not change.
    fn show_position(&mut self, position: f64, line: Option<i64>, playing: bool, sync_clock: bool) {
        let line = line.unwrap_or_else(|| line_at(&self.lines, position));
        let (length, line_changed, desktop) = self.shared.read(|s| {
            (s.current.as_ref().map_or(0.0, |song| song.seconds), s.line != line, s.desktop_lyrics)
        });
        let lit = self.lit_of(line);
        let now = if playing { unix_seconds() } else { 0.0 };
        let mut desktop_clock_changed = false;
        self.shared.live(|live| {
            live.progress = progress_at(position, length);
            live.elapsed = convert::clock(position);
            if line_changed || sync_clock {
                let since = if playing { now } else { 0.0 };
                let was_lit = live.lit;
                desktop_clock_changed = (lit >= 0.0 || was_lit >= 0.0)
                    && (was_lit.to_bits() != lit.to_bits()
                        || live.clock.to_bits() != position.to_bits()
                        || live.since.to_bits() != since.to_bits());
                live.lit = lit;
                live.clock = position;
                live.since = since;
            }
        });
        if line_changed {
            self.shared.update_lyrics_line(|s| {
                s.line = line;
                dress(&mut s.lyrics, line, s.browsing);
                sung(s);
                // Browsed lyrics stay where the person put them.
                if !s.browsing {
                    s.scroll_to = line;
                    s.scroll_tick += 1;
                }
            });
            self.desktop_lyrics();
        } else if desktop_clock_changed && desktop {
            self.show_desktop_lyrics();
        }
    }

    /// The song was moved to `position`, which it reaches soon.
    fn moved_to(&mut self, position: f64) {
        self.moved_to_line(position, None);
    }

    /// The song was moved to `position` (optionally targeting an explicit lyric
    /// `line` chosen by the user), which it reaches soon.
    fn moved_to_line(&mut self, position: f64, line: Option<i64>) {
        self.position = position;
        self.seeking = Some((position, Instant::now()));
        // Hold the word-lyric clock at `position` until the audio thread
        // actually reaches it (or stays paused there).
        self.show_position(position, line, false, true);
        self.tell_playback();
        self.speaker_lyrics();
    }

    // MARK: Listening together

    /// What plays here as the room is told it, if it is on NetEase.
    fn room_playback(&self) -> Option<together::Playback> {
        let song = self.queue.get(self.at).filter(|song| song.id > 0)?;
        Some(together::Playback { song: song.id, playing: !self.paused, progress: (self.position * 1000.0) as i64 })
    }

    /// The account may be in a room already, from here or elsewhere.
    fn find_room(&mut self) {
        if self.uid <= 0 || self.room.is_some() || !self.shared.read(|s| s.together && s.netease) {
            return;
        }
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let job = match room_call(together::STATUS, json!({})).await {
                Ok(data) if data["inRoom"].as_bool() == Some(true) => {
                    let inviter = data["roomInfo"]["creatorId"].as_i64().unwrap_or(0);
                    Job::TogetherEntered { info: data["roomInfo"].clone(), inviter, fresh: false }
                }
                _ => Job::TogetherNotEntered(None),
            };
            let _ = jobs.send(job);
        });
    }

    /// Join the room of `invitation`, or start one.
    fn enter_room(&mut self, invitation: Option<(String, i64)>) {
        if self.uid <= 0 {
            return self.shared.fail("登录后才能一起听");
        }
        if self.room.is_some() {
            return;
        }
        self.shared.update(|s| s.together_busy = true);
        let (jobs, me) = (self.jobs.clone(), self.uid);
        tokio::spawn(async move {
            let job = async {
                let status = room_call(together::STATUS, json!({})).await.map_err(|(_, message)| message)?;
                if status["inRoom"].as_bool() == Some(true) {
                    let inviter = status["roomInfo"]["creatorId"].as_i64().unwrap_or(me);
                    return Ok(Job::TogetherEntered { info: status["roomInfo"].clone(), inviter, fresh: false });
                }
                match invitation {
                    Some((room, inviter)) => {
                        room_call(together::ACCEPT, json!({ "refer": "inbox_invite", "roomId": room, "inviterId": param(inviter) })).await.map_err(|(_, message)| message)?;
                        let status = room_call(together::STATUS, json!({})).await.map_err(|(_, message)| message)?;
                        Ok(Job::TogetherEntered { info: status["roomInfo"].clone(), inviter, fresh: false })
                    }
                    None => {
                        let created = room_call(together::CREATE, json!({ "refer": "songplay_more" })).await.map_err(|(_, message)| message)?;
                        Ok(Job::TogetherEntered { info: created["roomInfo"].clone(), inviter: me, fresh: true })
                    }
                }
            }
            .await
            .unwrap_or_else(|message: String| Job::TogetherNotEntered(Some(message)));
            let _ = jobs.send(job);
        });
    }

    fn room_entered(&mut self, info: &Value, inviter: i64, fresh: bool) {
        let id = info["roomId"].as_str().map(str::to_string).or_else(|| info["roomId"].as_i64().map(|id| id.to_string())).unwrap_or_default();
        if id.is_empty() {
            self.shared.update(|s| s.together_busy = false);
            return self.shared.fail("没有拿到房间信息");
        }
        let creator = info["creatorId"].as_i64().unwrap_or(inviter);
        let (reports, mut outgoing) = mpsc::unbounded_channel::<together::Report>();
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            while let Some((path, body)) = outgoing.recv().await {
                if let Ok(data) = room_call(path, body).await
                    && path == together::HEARTBEAT
                {
                    let _ = jobs.send(Job::TogetherHeartbeat(data));
                }
            }
        });
        self.room_reports = Some(reports);
        self.room = Some(together::Room::new(id.clone(), creator, self.uid));
        let song = self.queue.get(self.at).map_or(0, |song| song.id);
        let link = together::share_link(&id, inviter, song);
        self.shared.update(|s| {
            s.together_busy = false;
            s.together_room = id;
            s.together_link = link;
        });
        self.show_members(info);
        if fresh {
            self.report_to_room(false);
        }
    }

    fn show_members(&mut self, info: &Value) {
        let me = self.uid;
        let users: Vec<TogetherUser> = info["roomUsers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|user| TogetherUser {
                id: user["userId"].as_i64().unwrap_or(0),
                name: user["nickname"].as_str().unwrap_or("").to_string(),
                avatar: convert::cover(user["avatarUrl"].as_str().unwrap_or(""), 120),
            })
            .collect();
        self.shared.update(|s| {
            s.together_alone = !users.iter().any(|user| user.id != me);
            s.together_users = users;
        });
    }

    /// Say goodbye to the room, which ends it for both sides.
    fn leave_room(&mut self) {
        let Some(room) = self.room.take() else { return };
        self.room_reports = None;
        self.room_pending = None;
        self.room_song_ended = None;
        self.room_reading = false;
        tokio::spawn(async move {
            let _ = room_call(together::END, json!({ "roomId": room.id })).await;
        });
        self.clear_room();
    }

    fn clear_room(&mut self) {
        self.shared.update(|s| {
            s.together_room.clear();
            s.together_link.clear();
            s.together_users.clear();
            s.together_alone = false;
            s.together_struggling = false;
        });
    }

    /// Something changed here: tell the room what it needs to know.
    fn report_to_room(&mut self, seek: bool) {
        if self.following || self.room.is_none() {
            return;
        }
        let Some(now) = self.room_playback() else { return };
        let list: Vec<i64> = self.queue.iter().map(|song| song.id).filter(|id| *id > 0).collect();
        let mode = self.shared.read(|s| together::mode_name(&s.mode));
        let Some(room) = &mut self.room else { return };
        for report in room.report(now, seek, &list, mode) {
            if let Some(reports) = &self.room_reports {
                let _ = reports.send(report);
            }
        }
    }

    /// Read the room when it is time, and do what waits on the song.
    fn room_tick(&mut self) {
        if let Some((token, command, received)) = self.room_pending.clone()
            && token == self.token
            && !self.shared.read(|s| s.buffering)
        {
            self.room_pending = None;
            self.follow_room(command, received);
        }
        if self.room_song_ended.is_some_and(|at| at.elapsed() >= ROOM_MOVES_ON) {
            self.room_song_ended = None;
            self.advance(true, true);
        }
        let now = self.room_playback();
        let Some(room) = &mut self.room else { return };
        if room.read_due() && !self.room_reading {
            self.room_reading = true;
            room.reading();
            let (jobs, id) = (self.jobs.clone(), room.id.clone());
            tokio::spawn(async move {
                let answer = room_call(together::READ, json!({ "roomId": id })).await.map_err(|(code, _)| code);
                let _ = jobs.send(Job::TogetherRead(answer));
            });
        }
        if room.members_due() {
            room.reading_members();
            let jobs = self.jobs.clone();
            tokio::spawn(async move {
                if let Ok(data) = room_call(together::STATUS, json!({})).await {
                    let info = (data["inRoom"].as_bool() == Some(true)).then(|| data["roomInfo"].clone());
                    let _ = jobs.send(Job::TogetherMembers(info));
                }
            });
        }
        if let Some(now) = now
            && let Some(report) = room.heartbeat(&now)
            && let Some(reports) = &self.room_reports
        {
            let _ = reports.send(report);
        }
    }

    fn room_members(&mut self, info: Option<Value>) {
        let id = self.room.as_ref().map(|room| room.id.clone());
        match info {
            Some(info) if id.as_deref() == info["roomId"].as_str() => self.show_members(&info),
            _ if id.is_some() => self.room_over(),
            _ => {}
        }
    }

    /// The room ended without us leaving it.
    fn room_over(&mut self) {
        self.room = None;
        self.room_reports = None;
        self.room_pending = None;
        self.room_reading = false;
        self.clear_room();
        self.shared.tell("一起听已结束");
    }

    fn room_read(&mut self, answer: Result<Value, i64>) {
        self.room_reading = false;
        let Some(room) = &mut self.room else { return };
        let data = match answer {
            Ok(data) => data,
            // The room or the sign-in is gone.
            Err(301 | 488) => return self.room_over(),
            Err(_) => {
                room.failed();
                let struggling = room.struggling();
                return self.shared.update(|s| s.together_struggling = struggling);
            }
        };
        let news = room.read(&data);
        self.shared.update(|s| s.together_struggling = false);
        let received = now_ms();
        if let Some(mode) = news.mode.as_deref() {
            let mode = match mode {
                "SINGLE_LOOP" => PlayMode::RepeatOne,
                "RANDOM" => PlayMode::Shuffle,
                _ => PlayMode::RepeatAll,
            };
            if self.shared.read(|s| s.mode != mode && s.mode != PlayMode::Heart) {
                self.following = true;
                self.set_mode(mode);
                self.following = false;
            }
        }
        let here: Vec<i64> = self.queue.iter().map(|song| song.id).collect();
        match news.list.filter(|list| !list.is_empty() && *list != here) {
            Some(list) => {
                let (client, jobs, command) = (enji_kit::client(), self.jobs.clone(), news.command);
                tokio::spawn(async move {
                    let songs = songs_of(&client, &list).await;
                    let _ = jobs.send(Job::TogetherList { songs, command, received });
                });
            }
            None => {
                if let Some(command) = news.command {
                    self.follow_room(command, received);
                }
            }
        }
    }

    /// Do what the room's last command says.
    fn follow_room(&mut self, command: together::Command, received: i64) {
        self.room_song_ended = None;
        let target = command.playback.song;
        // What really plays: the queue may have just moved to it.
        if self.shared.read(|s| s.current_id) != target {
            match self.queue.iter().position(|song| song.id == target) {
                Some(index) => {
                    self.following = true;
                    self.start(index);
                    self.following = false;
                    self.room_pending = Some((self.token, command, received));
                }
                None => {
                    let (client, jobs) = (enji_kit::client(), self.jobs.clone());
                    tokio::spawn(async move {
                        let song = songs_of(&client, &[target]).await.into_iter().next();
                        let _ = jobs.send(Job::TogetherSong { song, command, received });
                    });
                }
            }
            return;
        }
        if self.shared.read(|s| s.buffering) {
            self.room_pending = Some((self.token, command, received));
            return;
        }
        self.following = true;
        let position = command.position(now_ms(), received);
        if (position - self.position).abs() > together::CLOSE_ENOUGH {
            self.audio.seek(position);
            self.show_now_playing(Some(position));
            self.moved_to(position);
            if self.paused && !command.playback.playing {
                self.resume.place(self.at, position);
            }
        }
        if command.playback.playing == self.paused {
            self.toggle();
        }
        self.following = false;
    }

    // MARK: The listening record

    fn begin_listening(&mut self, song: &Song) {
        // Local songs, below 0, are not on NetEase.
        if song.id > 0 && self.uid > 0 && self.shared.read(|s| s.netease && s.report_listening) {
            self.ensure_listens();
            self.listens.begin(song.id);
            self.report_listens();
        }
    }

    fn finish_listening(&mut self, ended: bool) {
        if self.listens_loaded && self.listens.finish(ended) {
            self.report_listens();
        }
    }

    /// Send NetEase what waits, one request at a time.
    fn report_listens(&mut self) {
        self.reported_at = Instant::now();
        if self.account_sync_pending || self.uid <= 0 || !self.shared.read(|s| s.netease && s.report_listening) {
            return;
        }
        let Some(cookie) = enji_kit::cookie().or_else(store::cookie) else { return };
        self.ensure_listens();
        let Some(logs) = self.listens.next_batch() else { return };
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        tokio::spawn(async move {
            let taken = send_listens(&client, &cookie, logs).await;
            let _ = jobs.send(Job::Reported(taken));
        });
    }

    // MARK: Likes

    fn load_likes(&self) {
        let (client, jobs, uid) = (enji_kit::client(), self.jobs.clone(), self.uid);
        tokio::spawn(async move {
            if let Ok(r) = client.likelist(&enji_kit::query().param("uid", &param(uid))).await {
                let ids = r.body["ids"].as_array().map(|all| all.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
                let _ = jobs.send(Job::Liked(ids));
            }
        });
    }

    /// Like the playing song, or no longer: shown at once, undone if
    /// NetEase refuses.
    fn toggle_like(&mut self) {
        self.set_like(None);
    }

    fn set_like(&mut self, want: Option<bool>) {
        let (current, netease_signed_in) = self.shared.read(|s| {
            (s.current.clone(), s.netease && s.login == Login::In)
        });
        let Some(current_song) = current else {
            return;
        };
        if !netease_signed_in || current_song.id <= 0 {
            let currently = self.local_playlists.is_liked(&current_song);
            let like = want.unwrap_or(!currently);
            if like != currently {
                self.local_playlists.set_liked(&current_song, like);
                self.publish_local_playlists();
                self.refresh_opened_local_playlist(crate::playlists::LOCAL_LIKED_ID);
            }
            self.shared.update(|s| s.current_liked = like);
            self.show_now_playing(None);
            return;
        }
        self.ensure_online();
        let song = current_song.id;
        let currently = self.liked.contains(&song);
        let like = want.unwrap_or(!currently);
        if like == currently {
            self.show_now_playing(None);
            return;
        }
        if like {
            self.liked.insert(song);
        } else {
            self.liked.remove(&song);
        }
        self.shared.update(|s| s.current_liked = like);
        self.show_now_playing(None);
        let (client, shared, jobs, uid) = (enji_kit::client(), self.shared.clone(), self.jobs.clone(), self.uid);
        tokio::spawn(async move {
            let query = enji_kit::query().param("id", &param(song)).param("like", if like { "true" } else { "false" });
            let refused = match client.like(&query).await {
                Ok(r) => r.body["code"].as_i64() != Some(200),
                Err(_) => true,
            };
            if refused {
                shared.fail(if like { "收藏没有成功" } else { "取消收藏没有成功" });
            }
            // What NetEase has, either way.
            if let Ok(r) = client.likelist(&enji_kit::query().param("uid", &param(uid))).await {
                let ids = r.body["ids"].as_array().map(|all| all.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
                let _ = jobs.send(Job::Liked(ids));
            }
        });
    }

    // MARK: Comments and details

    fn set_panel_feature(&mut self, panel: Panel, on: bool) {
        self.shared.update(|s| {
            match panel {
                Panel::Comments => s.comments_enabled = on,
                Panel::Details => s.details_enabled = on,
                Panel::Lyrics => return,
            }
            save_settings(s);
        });
        if !on {
            self.invalidate_panel(panel);
        }
    }

    fn invalidate_panel(&mut self, panel: Panel) {
        match panel {
            Panel::Comments => {
                self.comments_generation += 1;
                self.comments_for = 0;
                self.comments_page = 0;
            }
            Panel::Details => {
                self.details_generation += 1;
                self.details_for = 0;
            }
            Panel::Lyrics => return,
        }
        self.shared.update(|s| clear_panel(s, &panel));
    }

    /// What the panel beside the cover shows, loaded for the playing song.
    fn load_panel(&mut self) {
        let (panel, song) = self.shared.read(|s| (s.panel.clone(), s.current.clone()));
        if !self.shared.read(|s| panel_allowed(s, &panel)) {
            return;
        }
        let Some(song) = song.filter(|song| song.id > 0) else { return };
        match panel {
            Panel::Comments if self.comments_for != song.id => {
                self.comments_for = song.id;
                self.comments_page = 0;
                self.load_comments(song.id, 1);
            }
            Panel::Details if self.details_for != song.id => {
                self.details_for = song.id;
                self.load_details(&song);
            }
            _ => {}
        }
    }

    fn load_comments(&mut self, song: i64, page: u32) {
        if !self.shared.read(|s| panel_result_current(s, &Panel::Comments, song)) {
            return;
        }
        self.comments_generation += 1;
        let generation = self.comments_generation;
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        self.shared.update(|s| s.comments_loading = true);
        tokio::spawn(async move {
            let query = enji_kit::query()
                .param("type", "0")
                .param("id", &param(song))
                .param("sortType", "2")
                .param("pageNo", &param(page))
                .param("pageSize", "30");
            let result = client.comment_new(&query).await
                .map(|r| r.body["data"].clone()).map_err(|e| e.to_string());
            let _ = jobs.send(Job::CommentsLoaded { song, generation, page, result });
        });
    }

    fn load_details(&mut self, song: &Song) {
        if !self.shared.read(|s| panel_result_current(s, &Panel::Details, song.id)) {
            return;
        }
        self.details_generation += 1;
        let generation = self.details_generation;
        let (client, jobs) = (enji_kit::client(), self.jobs.clone());
        let (id, album_id, artist_id) = (song.id, song.album_id, song.artist_id);
        let (album, artist) = (param(album_id), param(artist_id));
        let song_artists = song.artist_list.clone();
        let song_artists_text = song.artists.clone();
        self.shared.update(|s| s.details_loading = true);
        tokio::spawn(async move {
            let album_query = enji_kit::query().param("id", &album);
            let artist_query = enji_kit::query().param("id", &artist);
            let (album, artist) = tokio::join!(client.album(&album_query), client.artists(&artist_query));
            let album = album.map(|r| r.body["album"].clone()).unwrap_or(Value::Null);
            let artist = artist.map(|r| r.body["artist"].clone()).unwrap_or(Value::Null);
            let _ = jobs.send(Job::DetailsLoaded {
                song: id,
                generation,
                album,
                artist,
                album_id,
                artist_id,
                song_artists,
                song_artists_text,
            });
        });
    }

    fn toggle(&mut self) {
        let (has_song, buffering) = self.shared.read(|s| (s.current.is_some(), s.buffering));
        if !has_song || buffering {
            return;
        }
        // The song left last time has yet to load.
        if let Some(position) = self.left_at {
            self.start(self.at);
            self.start_at = Some(position);
            self.resume.place(self.at, position);
            return;
        }
        self.paused = !self.paused;
        if self.paused {
            self.resume.place(self.at, self.position);
        }
        if self.paused {
            self.audio.pause();
        } else {
            self.audio.resume();
        }
        let playing = !self.paused;
        self.shared.update(|s| s.playing = playing);
        self.report_to_room(false);
        self.show_now_playing(None);
        self.show_desktop_lyrics();
        self.speaker_lyrics();
        self.tell_playback();
        // Playing on ends browsing the lyrics.
        if playing && !self.scrolling {
            self.settle(None);
        }
    }

    fn set_sleep_timer(&mut self, minutes: i64) {
        if !(MIN_SLEEP_TIMER_MINUTES..=MAX_SLEEP_TIMER_MINUTES).contains(&minutes) {
            self.shared.fail("定时关闭时长需在 1 到 480 分钟之间");
            return;
        }
        let secs = (minutes as u64) * 60;
        let deadline = Instant::now() + Duration::from_secs(secs);
        self.sleep_timer = SleepTimer::Until { deadline, minutes };
        let configured = match self.sleep_timer {
            SleepTimer::Until { minutes, .. } => minutes,
            _ => 0,
        };
        let countdown = format_sleep_countdown(secs);
        self.shared.update(|s| {
            s.sleep_timer_active = true;
            s.sleep_timer_end_of_track = false;
            s.sleep_timer_minutes = configured;
            s.sleep_timer_countdown = countdown;
        });
    }

    fn set_sleep_timer_custom(&mut self, text: String) {
        match parse_sleep_timer_minutes(&text) {
            Ok(minutes) => self.set_sleep_timer(minutes),
            Err(message) => self.shared.fail(message),
        }
    }

    fn set_sleep_timer_end_of_track(&mut self) {
        self.sleep_timer = SleepTimer::EndOfTrack;
        self.shared.update(|s| {
            s.sleep_timer_active = true;
            s.sleep_timer_end_of_track = true;
            s.sleep_timer_minutes = 0;
            s.sleep_timer_countdown.clear();
        });
    }

    fn clear_sleep_timer(&mut self) {
        self.sleep_timer = SleepTimer::Off;
        if self.shared.read(|s| {
            s.sleep_timer_active
                || s.sleep_timer_end_of_track
                || s.sleep_timer_minutes != 0
                || !s.sleep_timer_countdown.is_empty()
        }) {
            self.shared.update(|s| {
                s.sleep_timer_active = false;
                s.sleep_timer_end_of_track = false;
                s.sleep_timer_minutes = 0;
                s.sleep_timer_countdown.clear();
            });
        }
    }

    /// Idempotently pause playback without ever resuming an already-paused track.
    fn pause_playback(&mut self) {
        let (has_song, buffering, playing) =
            self.shared.read(|s| (s.current.is_some(), s.buffering, s.playing));
        if !has_song {
            return;
        }
        if buffering {
            // `Job::Ready` checks `self.paused` and starts the stream paused.
            self.paused = true;
            return;
        }
        if self.left_at.is_some() {
            self.paused = true;
            if playing {
                self.shared.update(|s| s.playing = false);
                self.show_now_playing(None);
                self.show_desktop_lyrics();
                self.speaker_lyrics();
                self.tell_playback();
            }
            return;
        }
        if self.paused && !playing {
            return;
        }
        self.paused = true;
        self.resume.place(self.at, self.position);
        self.audio.pause();
        self.shared.update(|s| s.playing = false);
        self.shared.live(|live| {
            live.since = 0.0;
        });
        self.report_to_room(false);
        self.show_now_playing(None);
        self.show_desktop_lyrics();
        self.speaker_lyrics();
        self.tell_playback();
    }

    /// Park an ended track at 0:00 in the paused state so a subsequent `toggle()`
    /// reloads it cleanly instead of resuming a drained audio sink.
    fn stop_at_track_end(&mut self) {
        self.paused = true;
        self.left_at = Some(0.0);
        self.position = 0.0;
        self.resume.place(self.at, 0.0);
        self.audio.pause();
        self.shared.update(|s| s.playing = false);
        self.shared.live(|live| {
            live.progress = 0.0;
            live.elapsed = "0:00".into();
            live.since = 0.0;
        });
        self.report_to_room(false);
        self.show_now_playing(Some(0.0));
        self.show_desktop_lyrics();
        self.speaker_lyrics();
        self.tell_playback();
    }

    /// Advance the countdown sleep timer. Returns `true` when the deadline fired.
    fn tick_sleep_timer(&mut self) -> bool {
        let SleepTimer::Until { deadline, .. } = self.sleep_timer else {
            return false;
        };
        let now = Instant::now();
        if now >= deadline {
            self.clear_sleep_timer();
            self.pause_playback();
            return true;
        }
        let remaining = deadline.saturating_duration_since(now);
        let secs = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        let formatted = format_sleep_countdown(secs);
        if self.shared.read(|s| s.sleep_timer_countdown != formatted) {
            self.shared.update_scalars(|s| s.sleep_timer_countdown = formatted);
        }
        false
    }

    /// Back from browsing: the lines blurred again and the lyrics at the
    /// sung line, or at `line` when one was chosen.
    fn settle(&mut self, line: Option<i64>) {
        self.shared.update_lyrics_line(|s| {
            if let Some(line) = line {
                s.line = line;
            }
            s.browsing = false;
            dress(&mut s.lyrics, s.line, false);
            sung(s);
            s.scroll_to = s.line;
            s.scroll_tick += 1;
        });
        self.desktop_lyrics();
    }

    /// Where the song is, its lyric line, and the next song when it ends.
    fn tick(&mut self) {
        self.sync_mini_window_open();
        self.sync_transient_notices();
        let ui_lang_now = bern::platform::ui_language();
        if ui_lang_now != self.ui_lang_observed {
            self.ui_lang_observed = ui_lang_now;
            let system_fonts = self.system_fonts.clone();
            self.shared.update(|s| {
                if s.fonts_available {
                    s.font_options = fonts::build_options(
                        &s.custom_fonts,
                        &system_fonts,
                        &[&s.ui_font, &s.lyric_font, &s.track_font],
                    );
                }
            });
        }
        let web_ui_now = (bern::web_ui::available(), bern::web_ui::status());
        if web_ui_now != self.web_ui_observed {
            let became_available = !self.web_ui_observed.0 && web_ui_now.0;
            self.web_ui_observed = web_ui_now;
            if became_available
                && self.shared.read(|s| s.web_ui_enabled)
                && matches!(self.web_ui_observed.1, bern::web_ui::Status::Stopped)
            {
                let status = apply_web_ui(&self.shared);
                self.web_ui_observed = (bern::web_ui::available(), status);
            } else {
                sync_web_ui_state(&self.shared, self.web_ui_observed.0, &self.web_ui_observed.1);
            }
        }
        if self.desktop_save_after.is_some_and(|at| Instant::now() >= at) {
            self.flush_desktop_style();
        }
        // Media keys, headphones, Control Center and the like.
        for command in bern::now_playing::take_commands() {
            use bern::now_playing::Command;
            match command {
                Command::Play if self.paused => self.toggle(),
                Command::Pause if !self.paused => self.toggle(),
                Command::Play | Command::Pause => {}
                Command::Toggle => self.toggle(),
                Command::Next => self.handle(Job::Next),
                Command::Previous => self.handle(Job::Previous),
                Command::Seek(seconds) => {
                    let length = self.shared.read(|s| s.current.as_ref().map_or(0.0, |song| song.seconds));
                    if length > 0.0 {
                        self.handle(Job::Seek(seconds / length));
                    }
                }
                Command::Like(liked) => self.set_like(Some(liked)),
            }
        }
        // The desktop lyrics' bar; plugins' overlays have none.
        for (overlay, button) in bern::overlay::take_presses() {
            if overlay != "lyrics" {
                continue;
            }
            match button.as_str() {
                "previous" => self.handle(Job::Previous),
                "toggle" => self.toggle(),
                "next" => self.handle(Job::Next),
                "lock" => {
                    let locked = self.shared.read(|s| s.desktop_lyrics_locked);
                    self.handle(Job::SetDesktopLyricsLocked(!locked));
                }
                "style" if bern::window::is_open(desktop_style::SETTINGS_WINDOW_ID) => {
                    self.flush_desktop_style();
                    bern::window::close(desktop_style::SETTINGS_WINDOW_ID);
                }
                "style" => bern::window::open(desktop_style::SETTINGS_WINDOW_ID),
                "close" => self.handle(Job::SetDesktopLyrics(false)),
                _ => {}
            }
        }
        // Three seconds after the last scrolling by hand, while playing,
        // the lyrics go back to the sung line.
        let browsing = self.shared.read(|s| s.browsing);
        if browsing && !self.scrolling && !self.paused && self.scrolled_at.elapsed() >= Duration::from_secs(3) {
            self.settle(None);
        }
        self.normalization.flush_hints();
        let status = self.audio.status();
        if status.gain_token == Some(self.token)
            && self.normalization.acknowledged(status.effective_gain_db, status.bit_perfect_bypass)
        { self.tell_loudness(); }
        if let Some(message) = status.error {
            self.shared.fail(message);
        }
        if self.shared.read(|s| (s.usb_plugged, s.usb_refused, &s.usb_format) != (status.usb_plugged, status.usb_refused, &status.usb_format)) {
            self.shared.update(|s| {
                s.usb_plugged = status.usb_plugged;
                s.usb_refused = status.usb_refused;
                s.usb_format = status.usb_format.clone();
            });
        }
        if self.tick_sleep_timer() {
            if status.ended == Some(self.token) {
                self.finish_listening(true);
                self.stop_at_track_end();
            }
            return;
        }
        if status.ended == Some(self.token) {
            self.finish_listening(true);
            if matches!(self.sleep_timer, SleepTimer::EndOfTrack) {
                self.clear_sleep_timer();
                self.stop_at_track_end();
                return;
            }
            // In a room one side moves it on, and the other follows.
            if self.room.as_ref().is_some_and(|room| !room.leads()) {
                self.room_song_ended = Some(Instant::now());
            } else {
                return self.advance(true, true);
            }
        }
        self.room_tick();
        // What could not be sent is tried again now and then.
        if self.reported_at.elapsed() >= REPORT_AGAIN {
            self.report_listens();
        }
        // The song left last time has not loaded: the player has no place.
        if self.left_at.is_some() {
            return;
        }
        // A seek takes a while where the song has not downloaded yet: until
        // then the player still says where it was.
        if let Some((target, at)) = self.seeking {
            if (status.position - target).abs() > SEEK_ARRIVED && at.elapsed() < SEEK_WAIT {
                return;
            }
            self.seeking = None;
        }
        if (status.position - self.position).abs() < 0.05 {
            return;
        }
        let next_second = self.position.floor() != status.position.floor();
        self.position = status.position;
        if next_second { self.tell_playback(); }
        let position = status.position;
        if !self.paused && status.playing {
            self.listens.heard(position);
            self.resume.heard(self.at, position);
            // Played long enough to count once.
            let (id, length) = self.shared.read(|s| s.current.as_ref().map_or((0, 0.0), |song| (song.id, song.seconds)));
            if self.counted != self.token && id != 0 && length > 0.0 && position >= crate::plays::threshold(length) {
                self.counted = self.token;
                crate::plays::played(id);
                self.show_counts();
            }
        }
        self.show_position(position, None, status.playing, false);
        self.speaker_lyrics();
    }
}

/// The lyric line index sung at `position` seconds.
fn line_at(lines: &[lyrics::Line], position: f64) -> i64 {
    lines
        .iter()
        .rposition(|line| line.time <= position + 0.25)
        .unwrap_or(0) as i64
}

/// The lines a TV shows above the sung one, and from it on.
const NEAR_SHOWN_BEFORE: usize = 1;
const NEAR_SHOWN_AFTER: usize = 5;

/// Lines above and below the sung one that are near it: about half of
/// those a lyrics page shows over it, with the sung line a third of the way
/// down, and under it.
const NEAR_ABOVE: i64 = 2;
const NEAR_BELOW: i64 = 3;

/// The sung line, and how blurred each line is: beside the sung one the
/// half of the lines above and below that is next to it a little, the half
/// towards the edges more; while browsing, none.
fn dress(lines: &mut [LyricLine], sung: i64, browsing: bool) {
    for line in lines {
        line.current = line.key == sung;
        let near = if line.key < sung { NEAR_ABOVE } else { NEAR_BELOW };
        line.blur = match (line.key - sung).abs() {
            _ if browsing => 0.0,
            0 => 0.0,
            d if d <= near => 1.2,
            _ => 3.5,
        };
    }
}

/// NetEase's songs for a local song's name and singers; `None` when the
/// search failed.
async fn search_songs(client: &ApiClient, title: &str, artists: &str, limit: usize) -> Option<Vec<Value>> {
    let words = format!("{title} {artists}");
    let query = enji_kit::query().param("keywords", words.trim()).param("type", "1").param("limit", &limit.to_string());
    let r = client.cloudsearch(&query).await.ok()?;
    Some(r.body["result"]["songs"].as_array().cloned().unwrap_or_default())
}

/// The one of `found` that is the local song: the same name and first
/// singer, about as long.
fn best_match<'a>(found: &'a [Value], title: &str, artists: &str, seconds: f64) -> Option<&'a Value> {
    let wanted = enji_kit::copies::name_key(title, artists);
    found.iter().find(|one| {
        let singers: Vec<&str> = one["ar"].as_array().map(|all| all.iter().filter_map(|a| a["name"].as_str()).collect()).unwrap_or_default();
        let name = one["name"].as_str().unwrap_or("");
        let length = one["dt"].as_f64().unwrap_or(0.0) / 1000.0;
        let near = seconds <= 0.0 || length <= 0.0 || (length - seconds).abs() < 3.0;
        // Without singers in its tags, the name and length must do.
        let same = if artists.trim().is_empty() {
            enji_kit::copies::name_key(name, "") == enji_kit::copies::name_key(title, "")
        } else {
            singers.iter().any(|singer| enji_kit::copies::name_key(name, singer) == wanted)
        };
        same && near
    })
}

fn found_of(one: &Value) -> Found {
    Found {
        id: one["id"].as_i64().unwrap_or(0),
        album: one["al"]["id"].as_i64().unwrap_or(0),
        artist: one["ar"][0]["id"].as_i64().unwrap_or(0),
        cover: one["al"]["picUrl"].as_str().unwrap_or("").to_string(),
    }
}

/// A track known to be `found` on NetEase, or no NetEase song.
fn apply_match(track: &mut local::Track, found: Option<Found>, how: &str) {
    match found {
        Some(found) if found.id > 0 => {
            track.netease_id = found.id;
            track.netease_album = found.album;
            track.netease_artist = found.artist;
            if !found.cover.is_empty() {
                track.online_cover = found.cover;
            }
            track.matched = how.to_string();
        }
        _ => {
            track.netease_id = 0;
            track.netease_album = 0;
            track.netease_artist = 0;
            if how != "auto" {
                // The cover came with the song it was wrongly matched to.
                track.online_cover.clear();
            }
            track.matched = "none".into();
        }
    }
}

/// The cookies NetEase set, as one header.
fn cookie_of(cookies: &[String]) -> String {
    cookies
        .iter()
        .filter_map(|c| c.split(';').next())
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// What NetEase said when it refused, or `fallback`.
fn refusal(body: &Value, fallback: &str) -> String {
    body["message"]
        .as_str()
        .or(body["msg"].as_str())
        .or(body["body"]["message"].as_str())
        .filter(|text| !text.is_empty())
        .map_or_else(|| fallback.to_string(), |text| format!("{fallback}：{text}"))
}

/// The sung line, its translation and the next line with words, which a
/// phone shows under the cover.
fn sung(s: &mut State) {
    let at = s.lyrics.iter().position(|line| line.key == s.line);
    let now = at.map(|i| &s.lyrics[i]).filter(|line| !line.text.trim().is_empty());
    let next = at.and_then(|i| s.lyrics[i + 1..].iter().find(|line| !line.text.trim().is_empty()));
    let (text, translation) = now.map_or_else(Default::default, |line| (line.text.clone(), line.translation.clone()));
    s.lyric_now_ruby = now.map_or_else(String::new, |line| line.ruby.clone());
    s.lyric_next_ruby = next.map_or_else(String::new, |line| line.ruby.clone());
    s.lyric_now_path = now.map_or_else(String::new, |line| line.word_path.clone());
    s.lyric_now = text;
    s.lyric_now_translation = translation;
    s.lyric_next = next.map_or_else(String::new, |line| line.text.clone());
    let sung_at = at.unwrap_or(0);
    let words = |line: &&LyricLine| !line.text.trim().is_empty();
    let before: Vec<LyricLine> = s.lyrics[..sung_at].iter().rev().filter(words).take(NEAR_SHOWN_BEFORE).cloned().collect();
    let after = s.lyrics[sung_at..].iter().filter(words).take(NEAR_SHOWN_AFTER).cloned();
    s.lyrics_near = before.into_iter().rev().chain(after).collect();
}

/// How NetEase streams a song, such as `FLAC · 3139 kbps · 96 kHz`, from the
/// address it handed over. The format and sample rate are what was served,
/// which can be below the level asked for, so the line shows the real encode.
fn streamed(data: &serde_json::Value) -> String {
    let kind = data["type"].as_str().unwrap_or("").to_uppercase();
    let kbps = data["br"].as_i64().unwrap_or(0) / 1000;
    let rate = data["sr"].as_u64().and_then(|rate| u32::try_from(rate).ok()).unwrap_or(0);
    let mut parts = Vec::new();
    if !kind.is_empty() {
        parts.push(kind);
    }
    if kbps > 0 {
        parts.push(format!("{kbps} kbps"));
    }
    if rate > 0 {
        parts.push(local::kilohertz(rate));
    }
    parts.join(" · ")
}

/// Lines of lyrics as the lyrics page shows them.
fn shown_lines(lines: &[lyrics::Line]) -> Vec<LyricLine> {
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| LyricLine {
            key: i as i64,
            time: line.time,
            text: line.text.clone(),
            translation: line.translation.clone().unwrap_or_default(),
            translated: line.translation.is_some(),
            word_path: line.path(),
            ruby: line.ruby(),
            current: false,
            blur: 0.0,
        })
        .collect()
}

/// How many songs the account page ranks, and medals it shows.
const TOP_SONGS: usize = 8;
const MEDALS: usize = 16;

/// What the account page shows, read together.
pub struct AccountRead {
    profile: Option<Profile>,
    member: Option<bool>,
    gender: i64,
    birthday: i64,
    province: i64,
    city: i64,
    years: Vec<ListenYear>,
    report_urls: HashMap<i64, String>,
    top_all: Vec<Song>,
    top_week: Vec<Song>,
    medals: Vec<Medal>,
    medal_count: i64,
}

/// `1234567` as it reads: `1,234,567`.
fn grouped(number: i64) -> String {
    let digits = number.abs().to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    if number < 0 { format!("-{text}") } else { text }
}

/// What NetEase says of the account `id`, which has listened for `seconds`:
/// `user_detail`, `user_level`, `user_subcount` and `vip_info`.
fn profile_of(id: i64, detail: &Value, seconds: i64, level: &Value, counts: &Value, vip: &Value) -> Profile {
    let profile = &detail["profile"];
    let number = |value: &Value| grouped(value.as_i64().unwrap_or(0));
    let days = detail["createDays"].as_i64().unwrap_or(0);
    let member = vip["data"]["redVipLevel"].as_i64().unwrap_or(0) > 0;
    let until = vip["data"]["associator"]["expireTime"].as_i64().unwrap_or(0);
    let date = chrono::DateTime::from_timestamp_millis(until)
        .filter(|_| member)
        .map(|date| date.with_timezone(&chrono::Local).format("%Y.%m.%d").to_string());
    let badge = vip["data"]["redVipLevelIcon"].as_str().filter(|_| member).unwrap_or("");
    Profile {
        id,
        signature: profile["signature"].as_str().unwrap_or("").trim().to_string(),
        level: detail["level"].as_i64().unwrap_or(0),
        songs: number(&detail["listenSongs"]),
        hours: grouped(seconds / 3600),
        years: format!("{:.1}", days as f64 / 365.25),
        follows: number(&profile["follows"]),
        fans: number(&profile["followeds"]),
        events: number(&profile["eventCount"]),
        own_playlists: number(&counts["createdPlaylistCount"]),
        saved_playlists: number(&counts["subPlaylistCount"]),
        artists: number(&counts["artistCount"]),
        level_songs: number(&level["data"]["nowPlayCount"]),
        level_goal: number(&level["data"]["nextPlayCount"]),
        level_progress: level["data"]["progress"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0),
        vip_badge: MediaSource::new(secure(badge)),
        vip_until: date.unwrap_or_default(),
    }
}

/// Pictures come by `https`, as iOS asks of them.
fn secure(url: &str) -> String {
    url.strip_prefix("http://").map_or_else(|| url.to_string(), |rest| format!("https://{rest}"))
}

/// The years of `listen_data_year_report`, and any with only a report.
fn listen_years(report: &Value, reports: &HashMap<i64, String>) -> Vec<ListenYear> {
    let items = report["data"]["yearItems"].as_array().cloned().unwrap_or_default();
    let seconds = |year: i64| {
        items.iter().find(|item| item["year"].as_i64() == Some(year)).and_then(|item| item["playDuration"].as_i64()).unwrap_or(0)
    };
    let mut years: Vec<i64> = items
        .iter()
        .filter_map(|item| item["year"].as_i64())
        .chain(reports.keys().copied())
        .collect();
    years.sort_unstable_by(|a, b| b.cmp(a));
    years.dedup();
    let longest = years.iter().map(|&year| seconds(year)).max().unwrap_or(0).max(1);
    years
        .into_iter()
        .map(|year| ListenYear {
            year,
            name: year.to_string(),
            hours: grouped(seconds(year) / 3600),
            share: seconds(year) as f64 / longest as f64,
            has_report: reports.contains_key(&year),
        })
        .collect()
}

/// The songs of `user_record`, each with how often it played.
fn top_songs(records: &Value) -> Vec<Song> {
    let records = records.as_array().map_or(&[][..], Vec::as_slice);
    records
        .iter()
        .take(TOP_SONGS)
        .enumerate()
        .map(|(index, record)| {
            let mut song = convert::song(&record["song"], index, None);
            song.plays = record["playCount"].as_i64().unwrap_or(0);
            song
        })
        .collect()
}

/// The first of the medals of `user_medal`.
fn medals_of(medals: &Value) -> Vec<Medal> {
    let list = medals["data"]["obtainMedals"].as_array().map_or(&[][..], Vec::as_slice);
    list.iter()
        .take(MEDALS)
        .enumerate()
        .filter_map(|(index, medal)| {
            let picture = medal["medalPicUrl"].as_str().filter(|url| !url.is_empty())?;
            Some(Medal {
                id: index as i64,
                name: medal["medalName"].as_str().unwrap_or("").to_string(),
                picture: MediaSource::new(secure(picture)),
            })
        })
        .collect()
}

/// The cookie header for listening reports: the signed-in account's cookie
/// with the macOS desktop client profile appended so `clientlog.music.163.com`
/// accepts `eapi/feedback/weblog` on every platform.
fn listen_cookie(cookie: &str) -> String {
    let cookie = cookie.trim().trim_end_matches(';').trim_end();
    if cookie.is_empty() {
        LOG_PROFILE.to_string()
    } else {
        format!("{cookie}; {LOG_PROFILE}")
    }
}

fn listen_options(cookie: &str) -> RequestOption {
    let mut options = enji_kit::request_option(CryptoType::Eapi);
    options.domain = Some(LOG_DOMAIN.to_string());
    options.ua = Some(LOG_AGENT.to_string());
    options.cookie = Some(listen_cookie(cookie));
    options.e_r = Some(false);
    options
}

/// Send `logs` via NetEase's desktop `eapi` feedback channel: whether NetEase
/// took them.
async fn send_listens(client: &ApiClient, cookie: &str, logs: Vec<Value>) -> bool {
    let body = json!({ "logs": Value::Array(logs).to_string() });
    let options = listen_options(cookie);
    matches!(
        client.request(LOG_PATH, body, options).await,
        Ok(r) if r.body["code"].as_i64() == Some(200)
    )
}

/// A call to the room's service: what it answered in `data`, or its code
/// and what to tell the person.
async fn room_call(path: &'static str, body: Value) -> Result<Value, (i64, String)> {
    let crypto = if path == together::STATUS { CryptoType::Weapi } else { CryptoType::Eapi };
    let option = enji_kit::request_option(crypto);
    match enji_kit::client().request(path, body, option).await {
        Ok(r) if r.body["code"].as_i64() == Some(200) && r.body["data"]["success"].as_bool() != Some(false) => Ok(r.body["data"].clone()),
        Ok(r) => {
            let said = r.body["message"].as_str().or(r.body["data"]["failedMessage"].as_str()).unwrap_or("一起听请求失败");
            Err((r.body["code"].as_i64().unwrap_or(0), said.to_string()))
        }
        Err(NcmError::Api { code, msg }) => Err((code, if msg == "Unknown error" { "一起听请求失败".to_string() } else { msg })),
        Err(NcmError::AuthRequired(_)) => Err((301, "需要重新登录".to_string())),
        Err(_) => Err((0, "网络连接失败".to_string())),
    }
}

/// The songs `ids`, in that order.
async fn songs_of(client: &ApiClient, ids: &[i64]) -> Vec<Song> {
    const PAGE: usize = 250;
    let mut found = HashMap::new();
    for page in ids.chunks(PAGE) {
        let asked = page.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        if let Ok(r) = client.song_detail(&enji_kit::query().param("ids", &asked)).await {
            for song in convert::songs(&r.body["songs"], &r.body["privileges"]) {
                found.insert(song.id, song);
            }
        }
    }
    renumbered(ids.iter().filter_map(|id| found.remove(id)))
}

/// Namespaced scroll restore key for a detail view (`"{prefix}:{id}"`), or
/// empty when no valid id is open (which disables persistence in Bern).
fn scroll_key(prefix: &str, id: i64) -> String {
    if id != 0 {
        format!("{prefix}:{id}")
    } else {
        String::new()
    }
}

/// The header metadata of the open playlist `id`.
fn show_opened_meta(s: &mut State, id: i64, info: &Value, uid: i64) {
    s.opened = Some(convert::playlist(info));
    s.opened_scroll_key = scroll_key("playlist", id);
    s.opened_description = info["description"].as_str().unwrap_or("").trim().to_string();
    s.opened_owner_id = info["creator"]["userId"].as_i64().unwrap_or(0);
    s.opened_owner = info["creator"]["nickname"].as_str().unwrap_or("").to_string();
    s.opened_owner_avatar = convert::cover(info["creator"]["avatarUrl"].as_str().unwrap_or(""), 64);
    s.opened_meta = convert::playlist_meta(info);
    s.opened_owned = uid != 0 && info["creator"]["userId"].as_i64() == Some(uid);
    s.opened_is_default = s.default_playlist == id;
}

/// Number `songs` sequentially starting at `start` (`index` from `start`, `rank` from `start + 1`).
fn number_songs(songs: &mut [Song], start: usize) {
    for (offset, song) in songs.iter_mut().enumerate() {
        let index = (start + offset) as i64;
        song.index = index;
        song.rank = index + 1;
    }
}

/// The open playlist `id` showing `info` and its `songs`.
fn show_opened(s: &mut State, id: i64, info: &Value, mut songs: Vec<Song>, uid: i64) {
    show_opened_meta(s, id, info, uid);
    enji_kit::dress_all(&mut songs);
    arrange(&mut songs, &s.order, s.order_reversed);
    let len = songs.len() as i64;
    s.opened_songs = songs;
    s.opened_loading = false;
    s.opened_more = false;
    s.opened_loaded = len;
    s.opened_total = len;
}

/// Whether the currently playing song belongs to the open playlist (already
/// loaded into `opened_songs`, or present in its outline while streaming).
fn opened_has_current_in(s: &State, track_ids: &HashSet<i64>) -> bool {
    if s.current_id == 0 || s.opened.is_none() {
        return false;
    }
    s.opened_songs.iter().any(|song| song.id == s.current_id)
        || ((s.opened_loading || s.opened_more) && track_ids.contains(&s.current_id))
}

/// While streaming tracks in `Name` or `Artist` order, rows are re-sorted once
/// all batches arrive; defer jumping until that final arrangement finishes.
fn playlist_needs_final_sort(s: &State) -> bool {
    s.opened_more && matches!(s.order, SongOrder::Name | SongOrder::Artist)
}

/// Current row indices of every occurrence of `song_id` in `songs`.
fn playlist_match_indices(songs: &[Song], song_id: i64) -> Vec<i64> {
    songs.iter().filter(|song| song.id == song_id).map(|song| song.index).collect()
}

/// Pick the next matching row index after `previous`, wrapping to the first.
fn next_match_index(matches: &[i64], previous: Option<i64>) -> i64 {
    if let Some(prev) = previous
        && let Some(&next) = matches.iter().find(|&&idx| idx > prev)
    {
        return next;
    }
    matches[0]
}

/// Publish the successful file before a library scan can finish.
fn downloaded_copy(song: &mut Song, id: i64, url: &str) {
    if song.id == id && song.file.is_empty() {
        song.file = url.to_string();
        song.downloaded = true;
    }
}

/// Remove `at` from `queue`, keeping `play_next_count` consistent and clearing
/// any stale shuffle order. Returns the next queue index to play, or `None` if
/// the queue is now empty.
fn remove_current_from_queue<T>(
    queue: &mut Vec<T>,
    at: usize,
    play_next_count: &mut usize,
    shuffling: bool,
    shuffle: &mut Shuffle,
) -> Option<usize> {
    let count = queue.len();
    if count == 0 || at >= count {
        return None;
    }
    if count == 1 {
        queue.remove(at);
        *play_next_count = 0;
        shuffle.clear();
        return None;
    }
    let next = if *play_next_count > 0 && at + 1 < count {
        *play_next_count -= 1;
        // The first pending Play Next song sits at `at + 1` and shifts into `at`.
        at
    } else if shuffling {
        let picked = shuffle.next(count, at);
        if picked > at { picked - 1 } else { picked }
    } else if at + 1 < count {
        at
    } else {
        0
    };
    queue.remove(at);
    shuffle.clear();
    let max_next = queue.len().saturating_sub(next + 1);
    *play_next_count = (*play_next_count).min(max_next);
    Some(next)
}

/// Resolve deduplicated navigable artists (`id > 0`) from a structured list,
/// falling back to the legacy single `artist_id` + display string when empty.
fn resolve_artists(list: &[SongArtist], fallback_id: i64, fallback_name: &str) -> Vec<SongArtist> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for artist in list {
        if artist.id > 0 && seen.insert(artist.id) {
            let name = if artist.name.trim().is_empty() {
                fallback_name.trim().to_string()
            } else {
                artist.name.trim().to_string()
            };
            out.push(SongArtist { id: artist.id, name });
        }
    }
    if out.is_empty() && fallback_id > 0 {
        out.push(SongArtist {
            id: fallback_id,
            name: fallback_name.trim().to_string(),
        });
    }
    out
}

fn panel_allowed(s: &State, panel: &Panel) -> bool {
    match panel {
        Panel::Lyrics => true,
        Panel::Comments => s.netease && s.comments_enabled,
        Panel::Details => s.netease && s.details_enabled,
    }
}

fn panel_result_current(s: &State, panel: &Panel, song: i64) -> bool {
    panel_allowed(s, panel) && song > 0 && s.current_id == song
}

fn panel_response_current(s: &State, panel: &Panel, song: i64, generation: u64, expected: u64) -> bool {
    generation == expected && panel_result_current(s, panel, song)
}

fn clear_panel(s: &mut State, panel: &Panel) {
    if &s.panel == panel {
        s.panel = Panel::Lyrics;
        s.panel_open = false;
    }
    match panel {
        Panel::Comments => {
            s.comments.clear();
            s.comments_total = 0;
            s.comments_more = false;
            s.comments_loading = false;
        }
        Panel::Details => {
            s.details = None;
            s.details_loading = false;
        }
        Panel::Lyrics => {}
    }
}

/// What is downloading as the lists show it, and how far the playing song is.
fn downloads_changed(s: &mut State) {
    s.has_downloads = !s.downloads.is_empty();
    let current = s.downloads.iter().find(|download| download.id == s.current_id);
    s.current_downloading = current.is_some();
    s.current_download = current.map_or(0.0, |download| download.progress);
}

fn sort_playlists(s: &mut State) {
    s.liked_list = s.mine.iter().find(|list| list.liked && list.owned).cloned();
    s.created = s.mine.iter().filter(|list| list.owned && !list.liked).cloned().collect();
    s.collected = s.mine.iter().filter(|list| !list.owned).cloned().collect();
    s.has_created = !s.created.is_empty();
    s.has_collected = !s.collected.is_empty();
}

/// `songs` in `order` (or the reverse of it when `reversed`), numbered
/// again: as the list itself has them, the most played first, by title,
/// by singer, or the latest added first. Ties keep the list's own order.
fn arrange(songs: &mut [Song], order: &SongOrder, reversed: bool) {
    let key = |text: &str| text.to_lowercase();
    match order {
        SongOrder::Default => songs.sort_by_key(|song| song.place),
        SongOrder::Plays => songs.sort_by(|a, b| b.plays.cmp(&a.plays).then(a.place.cmp(&b.place))),
        SongOrder::Name => songs.sort_by(|a, b| key(&a.name).cmp(&key(&b.name)).then(a.place.cmp(&b.place))),
        SongOrder::Artist => songs.sort_by(|a, b| {
            key(&a.artists)
                .cmp(&key(&b.artists))
                .then(key(&a.name).cmp(&key(&b.name)))
                .then(a.place.cmp(&b.place))
        }),
        SongOrder::Added => songs.sort_by(|a, b| b.added.cmp(&a.added).then(a.place.cmp(&b.place))),
    }
    if reversed {
        songs.reverse();
    }
    for (i, song) in songs.iter_mut().enumerate() {
        song.index = i as i64;
        song.rank = i as i64 + 1;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn current_and_next_lyrics_keep_their_own_readings_and_clear_at_the_end() {
        let row = |key, text: &str, ruby: &str| super::LyricLine {
            key, time: key as f64, text: text.into(), translation: "translation".into(),
            translated: true, current: false, word_path: "0 0 1 2".into(),
            ruby: ruby.into(), blur: 0.0,
        };
        let mut state = super::initial_state();
        state.lyrics = vec![
            row(1, "今日", r#"[[0,2,"きょう"]]"#),
            row(2, " ", ""),
            row(3, "東京", r#"[[0,2,"とうきょう"]]"#),
        ];
        state.line = 1;
        super::sung(&mut state);
        assert_eq!(state.lyric_now, "今日");
        assert_eq!(state.lyric_now_translation, "translation");
        assert_eq!(state.lyric_now_path, "0 0 1 2");
        assert_eq!(state.lyric_now_ruby, r#"[[0,2,"きょう"]]"#);
        assert_eq!(state.lyric_next, "東京");
        assert_eq!(state.lyric_next_ruby, r#"[[0,2,"とうきょう"]]"#);
        state.line = 3;
        super::sung(&mut state);
        assert_eq!(state.lyric_now_ruby, r#"[[0,2,"とうきょう"]]"#);
        assert!(state.lyric_next.is_empty());
        assert!(state.lyric_next_ruby.is_empty());
        state.lyrics.clear();
        super::sung(&mut state);
        assert!(state.lyric_now.is_empty());
        assert!(state.lyric_now_ruby.is_empty());
        assert!(state.lyric_now_path.is_empty());
    }

    use super::{grouped, listen_years, medals_of, profile_of, secure, top_songs};
    use serde_json::{json, Value};
    use std::collections::HashMap;
    #[test]
    fn the_profile_reads_what_netease_says_of_the_account() {
        let detail = json!({
            "level": 9,
            "listenSongs": 1991,
            "createDays": 2600,
            "profile": { "signature": " 你好 ", "follows": 12, "followeds": 34 },
        });
        let level = json!({ "data": { "nowPlayCount": 991, "nextPlayCount": 2000, "progress": 0.4955 } });
        let counts = json!({ "createdPlaylistCount": 7, "subPlaylistCount": 10, "artistCount": 45 });
        let vip = json!({ "data": { "redVipLevel": 7, "redVipLevelIcon": "http://p.net/v.png", "associator": { "expireTime": 1_794_412_799_000_i64 } } });
        let profile = profile_of(7, &detail, 11_372_490, &level, &counts, &vip);
        assert_eq!(profile.signature, "你好");
        assert_eq!((profile.level, profile.songs.as_str(), profile.years.as_str()), (9, "1,991", "7.1"));
        assert_eq!((profile.follows.as_str(), profile.fans.as_str()), ("12", "34"));
        assert_eq!(profile.hours, "3,159");
        assert_eq!((profile.level_songs.as_str(), profile.level_goal.as_str()), ("991", "2,000"));
        assert_eq!(profile.vip_badge.url, "https://p.net/v.png");
        assert!(profile.vip_until.starts_with("2026."));
        // Without a membership there is no badge and no date.
        let none = profile_of(7, &detail, 0, &Value::Null, &Value::Null, &Value::Null);
        assert_eq!((none.vip_badge.url.as_str(), none.vip_until.as_str()), ("", ""));
    }

    #[test]
    fn numbers_read_in_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn years_come_from_the_listening_and_the_reports() {
        let report = json!({ "data": { "yearItems": [
            { "year": 2024, "playDuration": 7200 },
            { "year": 2025, "playDuration": 3600 },
        ] } });
        let reports = HashMap::from([
            (2026, "https://sg.music.163.com/ur/year2026?full_screen=true".to_string()),
            (2025, "https://y.music.163.com/st/year2025?full_screen=true".to_string()),
        ]);
        let years = listen_years(&report, &reports);
        let names: Vec<&str> = years.iter().map(|year| year.name.as_str()).collect();
        assert_eq!(names, ["2026", "2025", "2024"]);
        assert_eq!(years[1].hours, "1");
        assert_eq!(years[1].share, 0.5);
        assert_eq!(years[2].share, 1.0);
        assert_eq!(years.iter().map(|year| year.has_report).collect::<Vec<_>>(), [true, true, false]);
        // Nothing read at all is no years, not a fault.
        assert!(listen_years(&Value::Null, &HashMap::new()).is_empty());
    }

    #[test]
    fn the_ranking_keeps_how_often_each_song_played() {
        let records: Vec<Value> = (0..20).map(|n| json!({ "playCount": 100 - n, "song": { "id": n + 1, "name": "a" } })).collect();
        let songs = top_songs(&Value::Array(records));
        assert_eq!(songs.len(), super::TOP_SONGS);
        assert_eq!((songs[0].id, songs[0].plays), (1, 100));
        assert!(top_songs(&Value::Null).is_empty());
    }

    #[test]
    fn medals_without_a_picture_are_left_out() {
        let medals = json!({ "data": { "obtainMedals": [
            { "medalName": "a", "medalPicUrl": "http://p.net/a.png" },
            { "medalName": "b" },
        ] } });
        let found = medals_of(&medals);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].picture.url, "https://p.net/a.png");
        assert_eq!(secure("https://p.net/a.png"), "https://p.net/a.png");
    }

    use super::{SongOrder, arrange};
    use bern::media::MediaSource;
    use enji_protocol::enji::Song;

    pub(super) fn song(place: i64, name: &str, artists: &str, plays: i64, added: i64) -> Song {
        Song {
            id: place + 1,
            index: place,
            rank: place + 1,
            name: name.into(),
            artists: artists.into(),
            artist_list: Vec::new(),
            album: String::new(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 0.0,
            duration: String::new(),
            unavailable: false,
            vip: false,
            album_id: 0,
            artist_id: 0,
            file: String::new(),
            downloaded: false,
            plays,
            added,
            place,
        }
    }

    #[test]
    fn panel_features_default_on_and_keep_independent_preferences() {
        let defaults = super::state_from_settings(&json!({}));
        assert!(defaults.comments_enabled && defaults.details_enabled && defaults.bern_credit);
        let kept = super::state_from_settings(&json!({"comments_enabled": false, "details_enabled": true, "bern_credit": false}));
        assert!(!kept.comments_enabled && kept.details_enabled && !kept.bern_credit);
        let kept = super::state_from_settings(&json!({"comments_enabled": true, "details_enabled": false}));
        assert!(kept.comments_enabled && !kept.details_enabled);
        for comments in [false, true] {
            for details in [false, true] {
                let mut state = super::state_from_settings(&json!({}));
                state.comments_enabled = comments;
                state.details_enabled = details;
                let restored = super::state_from_settings(&super::settings_value(&state));
                assert_eq!((restored.comments_enabled, restored.details_enabled), (comments, details));
            }
        }
    }

    #[test]
    fn disabling_a_panel_closes_it_and_invalidates_its_results() {
        use super::{Panel, clear_panel, panel_allowed, panel_response_current};
        let mut state = super::state_from_settings(&json!({}));
        state.current_id = 42;
        state.panel = Panel::Comments;
        state.panel_open = true;
        state.comments_loading = true;
        state.comments_more = true;
        state.comments_total = 30;
        assert!(panel_response_current(&state, &Panel::Comments, 42, 1, 1));
        state.comments_enabled = false;
        clear_panel(&mut state, &Panel::Comments);
        assert_eq!(state.panel, Panel::Lyrics);
        assert!(!state.panel_open && !state.comments_loading && !state.comments_more);
        assert_eq!(state.comments_total, 0);
        assert!(!panel_allowed(&state, &Panel::Comments));
        assert!(panel_allowed(&state, &Panel::Details));
        assert!(!panel_response_current(&state, &Panel::Comments, 42, 1, 1));
        state.comments_enabled = true;
        assert!(!panel_response_current(&state, &Panel::Comments, 42, 1, 2));
        assert!(!panel_response_current(&state, &Panel::Comments, 41, 2, 2));
        assert!(panel_response_current(&state, &Panel::Comments, 42, 2, 2));
        state.panel = Panel::Details;
        state.details_loading = true;
        state.details_enabled = false;
        clear_panel(&mut state, &Panel::Details);
        assert_eq!(state.panel, Panel::Lyrics);
        assert!(!state.details_loading);
        assert!(!panel_allowed(&state, &Panel::Details));
    }

    #[test]
    fn only_successful_downloads_mark_the_matching_remote_song() {
        let mut track = song(0, "a", "artist", 0, 0);
        super::downloaded_copy(&mut track, 2, "file:///downloads/other.flac");
        assert!(!track.downloaded && track.file.is_empty());
        super::downloaded_copy(&mut track, 1, "file:///downloads/a.flac");
        assert!(track.downloaded);
        assert_eq!(track.file, "file:///downloads/a.flac");
        let mut imported = song(0, "a", "artist", 0, 0);
        imported.file = "file:///music/a.flac".into();
        super::downloaded_copy(&mut imported, 1, "file:///downloads/a.flac");
        assert!(!imported.downloaded);
        assert_eq!(imported.file, "file:///music/a.flac");
        let mut state = super::state_from_settings(&json!({}));
        state.current_id = 1;
        state.current = Some(song(0, "a", "artist", 0, 0));
        state.downloads.push(super::Download { id: 1, name: "a".into(), artists: "artist".into(), progress: 1.0 });
        super::downloads_changed(&mut state);
        assert!(state.current_downloading);
        assert!(!state.current.as_ref().unwrap().downloaded, "100 percent is not successful completion");
        state.downloads.clear();
        super::downloads_changed(&mut state);
        assert!(!state.current_downloading && state.current_download == 0.0);
    }

    #[test]
    fn songs_order_by_plays_title_singer_and_date_then_back() {
        let mut songs = vec![
            song(0, "b", "Zed", 1, 300),
            song(1, "A", "amy", 7, 100),
            song(2, "c", "Amy", 7, 200),
        ];
        let names = |songs: &[Song]| songs.iter().map(|song| song.name.clone()).collect::<Vec<_>>();
        arrange(&mut songs, &SongOrder::Plays, false);
        assert_eq!(names(&songs), ["A", "c", "b"], "ties keep the list's order");
        assert_eq!(songs.iter().map(|song| song.index).collect::<Vec<_>>(), [0, 1, 2]);
        arrange(&mut songs, &SongOrder::Plays, true);
        assert_eq!(names(&songs), ["b", "c", "A"]);
        assert_eq!(songs.iter().map(|song| (song.index, song.rank)).collect::<Vec<_>>(), [(0, 1), (1, 2), (2, 3)]);
        arrange(&mut songs, &SongOrder::Name, false);
        assert_eq!(names(&songs), ["A", "b", "c"], "case does not count");
        arrange(&mut songs, &SongOrder::Name, true);
        assert_eq!(names(&songs), ["c", "b", "A"]);
        arrange(&mut songs, &SongOrder::Artist, false);
        assert_eq!(names(&songs), ["A", "c", "b"]);
        arrange(&mut songs, &SongOrder::Artist, true);
        assert_eq!(names(&songs), ["b", "c", "A"]);
        arrange(&mut songs, &SongOrder::Added, false);
        assert_eq!(names(&songs), ["b", "c", "A"], "the latest first");
        arrange(&mut songs, &SongOrder::Added, true);
        assert_eq!(names(&songs), ["A", "c", "b"], "the earliest first");
        arrange(&mut songs, &SongOrder::Default, true);
        assert_eq!(names(&songs), ["c", "A", "b"]);
        arrange(&mut songs, &SongOrder::Default, false);
        assert_eq!(names(&songs), ["b", "A", "c"]);
        assert_eq!(songs[2].rank, 3);

        let defaults = super::state_from_settings(&json!({}));
        assert!(!defaults.order_reversed);
        let mut state = defaults;
        state.order = SongOrder::Added;
        state.order_reversed = true;
        let restored = super::state_from_settings(&super::settings_value(&state));
        assert_eq!(restored.order, SongOrder::Added);
        assert!(restored.order_reversed);
    }

    #[test]
    fn web_ui_port_parses_valid_and_rejects_invalid_values() {
        assert_eq!(super::parse_web_ui_port(""), Ok((0, String::new())));
        assert_eq!(super::parse_web_ui_port("   "), Ok((0, String::new())));
        assert_eq!(super::parse_web_ui_port("0"), Ok((0, "0".into())));
        assert_eq!(super::parse_web_ui_port(" 000 "), Ok((0, "0".into())));
        assert_eq!(super::parse_web_ui_port("8787"), Ok((8787, "8787".into())));
        assert_eq!(super::parse_web_ui_port(" 08787 "), Ok((8787, "8787".into())));
        assert_eq!(super::parse_web_ui_port("65535"), Ok((65535, "65535".into())));
        assert!(super::parse_web_ui_port("65536").is_err());
        assert!(super::parse_web_ui_port("-1").is_err());
        assert!(super::parse_web_ui_port("+8787").is_err());
        assert!(super::parse_web_ui_port("abc").is_err());
    }

    #[test]
    fn web_ui_settings_default_and_roundtrip() {
        let defaults = super::state_from_settings(&json!({}));
        assert!(!defaults.web_ui_available);
        assert!(!defaults.web_ui_enabled);
        assert_eq!(defaults.web_ui_port, "8787");
        assert!(!defaults.web_ui_running);
        assert!(defaults.web_ui_local_url.is_empty());
        assert!(defaults.web_ui_lan_url.is_empty());
        assert!(!defaults.web_ui_can_open);
        assert!(defaults.web_ui_error.is_empty());

        let mut state = defaults;
        state.web_ui_enabled = true;
        state.web_ui_port = "9090".into();
        let restored = super::state_from_settings(&super::settings_value(&state));
        assert!(restored.web_ui_enabled);
        assert_eq!(restored.web_ui_port, "9090");

        state.web_ui_port = String::new();
        let restored_auto = super::state_from_settings(&super::settings_value(&state));
        assert_eq!(restored_auto.web_ui_port, "");
    }

    #[test]
    fn real_ip_settings_default_and_roundtrip() {
        let defaults = super::state_from_settings(&json!({}));
        assert!(!defaults.real_ip_enabled);
        assert!(defaults.real_ip.is_empty());

        let mut state = defaults;
        state.real_ip_enabled = true;
        state.real_ip = "116.25.146.177".into();
        let restored = super::state_from_settings(&super::settings_value(&state));
        assert!(restored.real_ip_enabled);
        assert_eq!(restored.real_ip, "116.25.146.177");

        // Invalid persisted IP is ignored cleanly and falls back to empty (random CN IP).
        let broken = super::state_from_settings(&json!({
            "real_ip_enabled": true,
            "real_ip": "not-an-ip",
        }));
        assert!(broken.real_ip_enabled);
        assert!(broken.real_ip.is_empty());
    }
}

#[cfg(test)]
mod song_url_tests {
    use super::{ENHANCED_PROFILE, level, retried, song_url_agent, song_url_body, song_url_cookie, streamed};
    use enji_protocol::enji::Quality;
    use ncm_api_rs::NcmError;
    use serde_json::json;
    use std::{cell::Cell, time::Duration};

    const WAITS: [Duration; 3] = [Duration::ZERO; 3];

    #[test]
    fn every_quality_maps_to_the_level_the_service_takes() {
        for (quality, name) in [
            (Quality::Standard, "standard"),
            (Quality::Higher, "higher"),
            (Quality::Exhigh, "exhigh"),
            (Quality::Lossless, "lossless"),
            (Quality::Hires, "hires"),
            (Quality::Jyeffect, "jyeffect"),
            (Quality::Jymaster, "jymaster"),
            (Quality::Sky, "sky"),
            (Quality::Vivid, "vivid"),
        ] {
            assert_eq!(level(quality), name);
        }
    }

    #[test]
    fn lossless_tiers_ask_for_flac_and_lossy_tiers_for_mp3() {
        for name in ["lossless", "hires", "jyeffect", "jymaster", "sky"] {
            let body = song_url_body("42", name);
            assert_eq!(body["ids"], "[42]");
            assert_eq!(body["level"], name);
            assert_eq!(body["encodeType"], "flac", "{name}");
        }
        for name in ["standard", "higher", "exhigh", "vivid"] {
            let body = song_url_body("42", name);
            assert_eq!(body["encodeType"], "mp3", "{name}");
            assert!(body.get("immerseType").is_none(), "{name}");
        }
    }

    #[test]
    fn sky_asks_for_the_stereo_rendering() {
        // The service's default `sky` stream is 5.1; this player outputs
        // stereo, so the stereo rendering (`ste`) is asked for instead.
        assert_eq!(song_url_body("42", "sky")["immerseType"], "ste");
        for name in ["hires", "jyeffect", "jymaster"] {
            assert!(song_url_body("42", name).get("immerseType").is_none(), "{name}");
        }
    }

    #[test]
    fn only_enhanced_tiers_use_the_android_client_fields() {
        let cookie = song_url_cookie("jymaster", Some("MUSIC_U=abc")).unwrap();
        assert_eq!(cookie, format!("MUSIC_U=abc; {ENHANCED_PROFILE}"));
        let cookie = song_url_cookie("sky", Some("  MUSIC_U=abc; ")).unwrap();
        assert_eq!(cookie, format!("MUSIC_U=abc; {ENHANCED_PROFILE}"));
        assert!(song_url_cookie("sky", None).is_some_and(|cookie| cookie == ENHANCED_PROFILE));
        assert!(song_url_cookie("sky", Some("  ; ")).is_some_and(|cookie| cookie == ENHANCED_PROFILE));
        // One consistent Android client fingerprint, user agent included.
        assert!(ENHANCED_PROFILE.contains("os=android"));
        assert!(ENHANCED_PROFILE.contains("appver=9.5.61"));
        assert!(ENHANCED_PROFILE.contains("osver=14"));
        assert!(ENHANCED_PROFILE.contains("channel=xiaomi"));
        for name in ["standard", "higher", "exhigh", "lossless", "hires"] {
            assert_eq!(song_url_cookie(name, Some("MUSIC_U=abc")), None, "{name}");
            assert_eq!(song_url_agent(name), "pc", "{name}");
        }
        for name in ["jyeffect", "jymaster", "sky", "vivid"] {
            assert!(song_url_cookie(name, Some("MUSIC_U=abc")).is_some(), "{name}");
            assert_eq!(song_url_agent(name), "android", "{name}");
        }
    }

    #[test]
    fn listening_reports_use_the_desktop_eapi_profile() {
        use super::{LOG_AGENT, LOG_DOMAIN, LOG_PROFILE, listen_cookie, listen_options};
        use ncm_api_rs::CryptoType;

        assert_eq!(listen_cookie("MUSIC_U=abc"), format!("MUSIC_U=abc; {LOG_PROFILE}"));
        assert_eq!(listen_cookie("  MUSIC_U=abc; "), format!("MUSIC_U=abc; {LOG_PROFILE}"));
        assert_eq!(listen_cookie("  ; "), LOG_PROFILE);

        let options = listen_options("MUSIC_U=abc; __csrf=xyz");
        assert_eq!(options.crypto, CryptoType::Eapi);
        assert_eq!(options.domain.as_deref(), Some(LOG_DOMAIN));
        assert_eq!(options.ua.as_deref(), Some(LOG_AGENT));
        assert_eq!(options.e_r, Some(false));
        let cookie = options.cookie.as_deref().unwrap_or("");
        assert!(cookie.contains("MUSIC_U=abc"));
        assert!(cookie.contains("__csrf=xyz"));
        assert!(cookie.contains("os=osx"));
    }

    #[test]
    fn the_shown_format_is_the_encode_served_with_its_sample_rate() {
        assert_eq!(
            streamed(&json!({"type": "flac", "br": 3139782, "sr": 96000, "level": "jyeffect"})),
            "FLAC · 3139 kbps · 96 kHz"
        );
        assert_eq!(
            streamed(&json!({"type": "mp3", "br": 320002, "sr": 44100, "level": "exhigh"})),
            "MP3 · 320 kbps · 44.1 kHz"
        );
        assert_eq!(streamed(&json!({"type": "flac", "br": 1027934, "sr": 0})), "FLAC · 1027 kbps");
        // A sample rate that does not fit must not truncate into a made-up one.
        assert_eq!(streamed(&json!({"type": "flac", "br": 1027934, "sr": 5_000_000_000u64})), "FLAC · 1027 kbps");
    }

    #[test]
    fn quality_settings_roundtrip_through_the_saved_names() {
        use super::{settings_value, state_from_settings};
        for quality in [
            Quality::Standard,
            Quality::Higher,
            Quality::Exhigh,
            Quality::Lossless,
            Quality::Hires,
            Quality::Jyeffect,
            Quality::Jymaster,
            Quality::Sky,
            Quality::Vivid,
        ] {
            let saved = json!({"quality": format!("{quality:?}")});
            assert_eq!(state_from_settings(&saved).quality, quality);
        }
        assert_eq!(state_from_settings(&json!({"quality": "Unknown"})).quality, Quality::Exhigh);
        let mut state = state_from_settings(&json!({"quality": "Jymaster"}));
        state.quality = Quality::Sky;
        assert_eq!(settings_value(&state)["quality"], "Sky");
    }

    fn refused() -> NcmError {
        NcmError::InvalidParam("Unknown error".into())
    }

    #[tokio::test]
    async fn a_refusal_is_tried_again_until_it_passes() {
        let calls = Cell::new(0);
        let answer = retried(&WAITS, || {
            calls.set(calls.get() + 1);
            let call = calls.get();
            async move { if call < 3 { Err(refused()) } else { Ok(call) } }
        })
        .await;
        assert_eq!(answer.unwrap(), 3);
    }

    #[tokio::test]
    async fn a_refusal_that_lasts_comes_back_after_every_try() {
        let calls = Cell::new(0);
        let answer: Result<(), _> = retried(&WAITS, || {
            calls.set(calls.get() + 1);
            async { Err(refused()) }
        })
        .await;
        assert!(matches!(answer, Err(NcmError::InvalidParam(_))));
        assert_eq!(calls.get(), WAITS.len() + 1);
    }

    #[tokio::test]
    async fn other_failures_are_not_tried_again() {
        let calls = Cell::new(0);
        let answer: Result<(), _> = retried(&WAITS, || {
            calls.set(calls.get() + 1);
            async { Err(NcmError::Timeout("slow".into())) }
        })
        .await;
        assert!(matches!(answer, Err(NcmError::Timeout(_))));
        assert_eq!(calls.get(), 1);
    }
}

/// Asks the live service with the signed-in account's cookie; ignored so the
/// test suite stays offline. Run one explicitly:
/// `ENJI_LIVE_QUALITY=1 cargo test -p enji-core --lib live_quality -- --ignored --nocapture`
#[cfg(test)]
mod live_quality_tests {
    use super::{level, song_url, streamed};
    use enji_protocol::enji::Quality;
    use std::time::Duration;

    #[tokio::test]
    #[ignore = "asks the live service with the signed-in account"]
    async fn asks_every_tier_for_a_song_and_reports_what_was_served() {
        if std::env::var("ENJI_LIVE_QUALITY").as_deref() != Ok("1") {
            return;
        }
        let id = std::env::var("ENJI_SONG").unwrap_or_else(|_| "16431842".to_string());
        let client = enji_kit::client();
        for quality in [
            Quality::Standard,
            Quality::Higher,
            Quality::Exhigh,
            Quality::Lossless,
            Quality::Hires,
            Quality::Jyeffect,
            Quality::Jymaster,
            Quality::Sky,
            Quality::Vivid,
        ] {
            let name = level(quality);
            let response = song_url(&client, "probe", &id, name).await.expect("song address");
            let data = &response.body["data"][0];
            println!(
                "asked {name:9} -> served {:7} type {:4} br {:>7} sr {:>6} size {:>9} trial {} — {}",
                data["level"].as_str().unwrap_or("-"),
                data["type"].as_str().unwrap_or("-"),
                data["br"].as_i64().unwrap_or(0),
                data["sr"].as_i64().unwrap_or(0),
                data["size"].as_i64().unwrap_or(0),
                !data["freeTrialInfo"].is_null(),
                streamed(data),
            );
            tokio::time::sleep(Duration::from_millis(900)).await;
        }
        let streak: usize = std::env::var("ENJI_LIVE_STREAK").ok().and_then(|value| value.parse().ok()).unwrap_or(0);
        let mut answered = 0usize;
        for round in 0..streak {
            let name = ["jyeffect", "jymaster", "sky"][round % 3];
            let response = match song_url(&client, "streak", &id, name).await {
                Ok(response) => response,
                Err(error) => panic!("streak round {round} ({name}): {error}"),
            };
            let data = &response.body["data"][0];
            assert!(!data["url"].as_str().unwrap_or("").is_empty(), "streak round {round} ({name}): no address");
            answered += 1;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        if streak > 0 {
            println!("streak: {answered}/{streak} enhanced-tier requests answered with an address");
        }
    }
}

/// Sends a real `startplay` + `play` pair through `send_listens` and checks
/// that NetEase records it in both recent plays and `user_record` (`playCount`).
/// Ignored so the test suite stays offline; run with:
/// `ENJI_LIVE_LISTENS=1 ENJI_SONG=<id> cargo test -p enji-core --lib live_listens -- --ignored --nocapture`
#[cfg(test)]
mod live_listens_tests {
    use super::send_listens;
    use crate::listens::{played, started};
    use enji_kit::store;
    use std::time::Duration;

    #[tokio::test]
    #[ignore = "reports a real listening event to the signed-in NetEase account"]
    async fn reports_startplay_and_play_into_recent_and_rankings() {
        if std::env::var("ENJI_LIVE_LISTENS").as_deref() != Ok("1") {
            return;
        }
        let cookie = store::cookie().expect("signed-in NetEase cookie");
        let client = enji_kit::client();
        let status = client.login_status(&enji_kit::query()).await.expect("login_status");
        let uid = status.body["profile"]["userId"]
            .as_i64()
            .or_else(|| status.body["data"]["profile"]["userId"].as_i64())
            .expect("signed-in uid");
        let song_id: i64 = std::env::var("ENJI_SONG")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(39224659);

        let all_query = enji_kit::query().param("uid", &uid.to_string()).param("type", "0");
        let before = client.user_record(&all_query).await.expect("user_record before");
        let before_count = before.body["allData"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["song"]["id"].as_i64() == Some(song_id)))
            .and_then(|r| r["playCount"].as_i64())
            .unwrap_or(0);

        assert!(send_listens(&client, &cookie, vec![started(song_id)]).await, "startplay accepted");
        tokio::time::sleep(Duration::from_secs(2)).await;
        let play_event = played(song_id, 120, true).expect("play report");
        assert!(send_listens(&client, &cookie, vec![play_event]).await, "play accepted");

        tokio::time::sleep(Duration::from_secs(4)).await;

        let recent = client
            .record_recent_song(&enji_kit::query().param("limit", "5"))
            .await
            .expect("record_recent_song");
        let recent_top = recent.body["data"]["list"][0]["data"]["id"].as_i64();
        let after = client.user_record(&all_query).await.expect("user_record after");
        let after_count = after.body["allData"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["song"]["id"].as_i64() == Some(song_id)))
            .and_then(|r| r["playCount"].as_i64())
            .unwrap_or(0);

        println!("song {song_id}: recent_top={recent_top:?}, playCount {before_count} -> {after_count}");
        assert_eq!(recent_top, Some(song_id), "song should appear at top of recent plays");
        assert!(after_count > before_count, "playCount should increment ({before_count} -> {after_count})");
    }
}

/// Downloads a real song into a temporary song cache and reads it back from
/// disk, exercising the metadata the service returns. Ignored so the test
/// suite stays offline; run with:
/// `ENJI_LIVE_CACHE=1 cargo test -p enji-core --lib live_cache -- --ignored --nocapture`
#[cfg(test)]
mod live_cache_tests {
    use super::song_url;
    use crate::audio::Stream;
    use crate::song_cache::{self, Cache};
    use std::io::Read;
    use std::time::Instant;

    #[tokio::test]
    #[ignore = "downloads a real song into a temporary song cache"]
    async fn keeps_a_downloaded_song_and_reads_it_back() {
        if std::env::var("ENJI_LIVE_CACHE").as_deref() != Ok("1") {
            return;
        }
        let id = std::env::var("ENJI_SONG").unwrap_or_else(|_| "16431842".to_string());
        let song_id: i64 = id.parse().expect("song id");
        let quality = std::env::var("ENJI_LIVE_CACHE_LEVEL").unwrap_or_else(|_| "jyeffect".to_string());
        let client = enji_kit::client();
        let answer = song_url(&client, "cache", &id, &quality).await.expect("song address");
        let data = answer.body["data"][0].clone();
        assert!(data["freeTrialInfo"].is_null(), "a preview is not cacheable");
        let served = song_cache::served(song_id, &data).expect("a known served level and kind");
        let expected = served.size.expect("the service states the size");
        let url = data["url"].as_str().expect("address").to_string();
        let dir = std::env::temp_dir().join(format!("enji-song-cache-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::new(dir.clone(), 2 * 1024 * 1024 * 1024);
        let mut response = reqwest::Client::new()
            .get(&url)
            .send()
            .await
            .expect("download")
            .error_for_status()
            .expect("status");
        let (stream, pending) = cache.begin(song_id, &served, response.content_length()).expect("begin");
        let started = std::time::Instant::now();
        while let Some(chunk) = response.chunk().await.expect("chunk") {
            stream.push(&chunk);
        }
        stream.finish();
        let len = pending.commit().expect("commit");
        assert_eq!(len, expected);
        // A second playback at the same served level and kind is served from disk.
        let cached = cache.lookup(song_id, &served.level, &served.kind, served.size).expect("cache hit");
        let mut reader = cached.open_complete().expect("complete cached stream");
        let mut head = [0u8; 16];
        reader.read_exact(&mut head).expect("cached bytes");
        // Another level never plays this entry.
        assert!(cache.lookup(song_id, "standard", &served.kind, None).is_none());
        println!(
            "cached {} {} ({len} bytes, downloaded in {:.2}s) and read {} bytes back",
            served.level,
            served.kind,
            started.elapsed().as_secs_f64(),
            head.len()
        );
        drop(cached);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn download_into(mut stream: Stream, mut response: reqwest::Response) -> (usize, u64) {
        let (mut chunks, mut bytes) = (0usize, 0u64);
        while let Some(chunk) = response.chunk().await.expect("chunk") {
            bytes += chunk.len() as u64;
            chunks += 1;
            stream.push(&chunk);
        }
        stream.finish();
        (chunks, bytes)
    }

    fn read_all(stream: &Stream) -> usize {
        let mut reader = stream.open_complete().expect("complete stream");
        let mut buf = vec![0u8; 64 * 1024];
        let mut read = 0usize;
        loop {
            let n = reader.read(&mut buf).expect("read");
            if n == 0 {
                break;
            }
            read += n;
        }
        read
    }

    /// Measures the same song twice through the current no-cache path and twice
    /// through the cache: HTTP audio requests/bytes, bytes written to disk,
    /// temp-file creation and deletion, bytes read back and wall time.
    #[tokio::test]
    #[ignore = "downloads a real song and measures cache savings"]
    async fn measures_disk_and_network_savings() {
        if std::env::var("ENJI_LIVE_CACHE_METRICS").as_deref() != Ok("1") {
            return;
        }
        let id = std::env::var("ENJI_SONG").unwrap_or_else(|_| "16431842".to_string());
        let song_id: i64 = id.parse().expect("song id");
        let quality = std::env::var("ENJI_LIVE_CACHE_LEVEL").unwrap_or_else(|_| "jyeffect".to_string());
        let client = enji_kit::client();
        let http = reqwest::Client::new();

        // No cache: what Enji does today on every play — song URL, CDN GET into
        // a temporary Stream, read it, then the stream's Drop deletes the file.
        for play in 1..=2 {
            let api = Instant::now();
            let answer = song_url(&client, "measure", &id, &quality).await.expect("song address");
            let api_time = api.elapsed();
            let data = answer.body["data"][0].clone();
            let _served = song_cache::served(song_id, &data).expect("served");
            let url = data["url"].as_str().expect("url").to_string();
            let t = Instant::now();
            let response = http.get(&url).send().await.expect("get").error_for_status().expect("status");
            let stream = Stream::new(response.content_length());
            let path = stream.backing_path().expect("temp file");
            let (chunks, bytes) = download_into(stream.clone(), response).await;
            let file_len = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            let read = read_all(&stream);
            let elapsed = t.elapsed();
            drop(stream);
            let deleted = !path.exists();
            println!(
                "no-cache play {play}: api=1 ({api_time:.2?}), audio GET=1, audio bytes={bytes}, disk={chunks} writes/{file_len}B temp file, read={read}B, temp deleted={deleted}, download+read={elapsed:.2?}"
            );
        }

        // With cache: first play downloads into a cache data file and commits
        // its JSON sidecar; the second play is served from disk.
        let dir = std::env::temp_dir().join(format!("enji-song-cache-metrics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::new(dir.clone(), 2 * 1024 * 1024 * 1024);
        for play in 1..=2 {
            let api = Instant::now();
            let answer = song_url(&client, "measure", &id, &quality).await.expect("song address");
            let api_time = api.elapsed();
            let data = answer.body["data"][0].clone();
            let served = song_cache::served(song_id, &data).expect("served");
            let url = data["url"].as_str().expect("url").to_string();
            let lookup = Instant::now();
            if let Some(cached) = cache.lookup(song_id, &served.level, &served.kind, served.size) {
                let lookup_time = lookup.elapsed();
                let t = Instant::now();
                let read = read_all(&cached);
                let elapsed = t.elapsed();
                println!(
                    "cache play {play}: api=1 ({api_time:.2?}), audio GET=0, audio bytes=0, disk writes=0, lookup={lookup_time:.2?}, read={read}B, lookup+read={elapsed:.2?}"
                );
                drop(cached);
                continue;
            }
            let t = Instant::now();
            let response = http.get(&url).send().await.expect("get").error_for_status().expect("status");
            let (stream, pending) = cache.begin(song_id, &served, response.content_length()).expect("begin");
            let (chunks, bytes) = download_into(stream.clone(), response).await;
            let len = pending.commit().expect("commit");
            let files: Vec<(String, u64)> = std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(Result::ok)
                .map(|entry| (entry.file_name().to_string_lossy().to_string(), entry.metadata().map(|meta| meta.len()).unwrap_or(0)))
                .collect();
            let read = read_all(&stream);
            drop(stream);
            let elapsed = t.elapsed();
            println!(
                "cache play {play}: api=1 ({api_time:.2?}), audio GET=1, audio bytes={bytes}, disk={chunks} writes/{len}B data file + sidecar {files:?}, read={read}B, download+commit+read={elapsed:.2?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod detail_stack_tests {
    use super::DetailStacks;
    use enji_protocol::enji::Detail;

    #[test]
    fn opening_overlay_from_subpage_starts_clean_and_keeps_base() {
        let mut stacks = DetailStacks::default();
        stacks.push(Detail::Playlist, 10);
        assert_eq!(stacks.base_detail(), Detail::Playlist);
        assert_eq!(stacks.overlay_detail(), Detail::Page);

        assert!(stacks.set_overlay(true));
        assert_eq!(stacks.base_detail(), Detail::Playlist);
        assert_eq!(stacks.overlay_detail(), Detail::Page);
        assert_eq!(stacks.active_top(), Some((Detail::Playlist, 10)));

        // Extra back while overlay has no detail does not pop the base subpage.
        assert!(!stacks.pop());
        assert_eq!(stacks.base_detail(), Detail::Playlist);
        assert_eq!(stacks.active_top(), Some((Detail::Playlist, 10)));

        assert!(stacks.set_overlay(false));
        assert_eq!(stacks.base_detail(), Detail::Playlist);
        assert_eq!(stacks.overlay_detail(), Detail::Page);
    }

    #[test]
    fn overlay_can_open_even_the_same_detail_and_pop_back_to_search() {
        let mut stacks = DetailStacks::default();
        stacks.push(Detail::Playlist, 10);
        assert!(stacks.set_overlay(true));

        stacks.push(Detail::Playlist, 10);
        assert_eq!(stacks.overlay_detail(), Detail::Playlist);
        assert_eq!(stacks.active_top(), Some((Detail::Playlist, 10)));

        stacks.push(Detail::Artist, 20);
        assert_eq!(stacks.overlay_detail(), Detail::Artist);
        assert_eq!(stacks.active_top(), Some((Detail::Artist, 20)));

        assert!(stacks.pop());
        assert_eq!(stacks.overlay_detail(), Detail::Playlist);
        assert_eq!(stacks.active_top(), Some((Detail::Playlist, 10)));

        assert!(stacks.pop());
        assert_eq!(stacks.overlay_detail(), Detail::Page);
        assert_eq!(stacks.base_detail(), Detail::Playlist);
        assert_eq!(stacks.active_top(), Some((Detail::Playlist, 10)));
    }

    #[test]
    fn closing_overlay_clears_overlay_details_and_keeps_base() {
        let mut stacks = DetailStacks::default();
        stacks.push(Detail::Album, 1);
        assert!(stacks.set_overlay(true));
        stacks.push(Detail::Playlist, 2);
        assert_eq!(stacks.active_top(), Some((Detail::Playlist, 2)));

        assert!(stacks.set_overlay(false));
        assert_eq!(stacks.overlay_detail(), Detail::Page);
        assert_eq!(stacks.base_detail(), Detail::Album);
        assert_eq!(stacks.active_top(), Some((Detail::Album, 1)));
    }

    #[test]
    fn remove_kind_strips_from_both_stacks() {
        let mut stacks = DetailStacks::default();
        stacks.push(Detail::Account, 7);
        assert!(stacks.set_overlay(true));
        stacks.push(Detail::Account, 7);

        stacks.remove_kind(&Detail::Account);
        assert_eq!(stacks.base_detail(), Detail::Page);
        assert_eq!(stacks.overlay_detail(), Detail::Page);
        assert_eq!(stacks.active_top(), None);
    }
}

#[cfg(test)]
mod heart_mode_settings_tests {
    use super::{settings_value, state_from_settings};
    use enji_protocol::enji::PlayMode;
    use serde_json::json;

    #[test]
    fn heart_mode_survives_settings_roundtrip() {
        let state = state_from_settings(&json!({
            "netease": true,
            "heart_mode": true,
            "mode": "Heart",
        }));
        assert_eq!(state.mode, PlayMode::Heart);

        let saved = settings_value(&state);
        assert_eq!(saved["mode"], "Heart");

        let restored = state_from_settings(&saved);
        assert_eq!(restored.mode, PlayMode::Heart);
    }

    #[test]
    fn heart_mode_falls_back_when_feature_or_netease_is_off() {
        let feature_off = state_from_settings(&json!({
            "netease": true,
            "heart_mode": false,
            "mode": "Heart",
        }));
        assert_eq!(feature_off.mode, PlayMode::RepeatAll);

        let netease_off = state_from_settings(&json!({
            "netease": false,
            "heart_mode": true,
            "mode": "Heart",
        }));
        assert_eq!(netease_off.mode, PlayMode::RepeatAll);
    }
}

#[cfg(test)]
mod mini_window_tests {
    use super::{settings_value, state_from_settings, sync_mini_derived};
    use enji_protocol::enji::{Appearance, DesktopLyricEffect, MiniWindowTheme, Song};
    use serde_json::json;

    #[test]
    fn mini_window_settings_defaults_and_roundtrip() {
        let defaults = state_from_settings(&json!({}));
        assert!(!defaults.mini_window);
        assert!(defaults.mini_window_blur);
        assert!(defaults.mini_window_snap);
        assert_eq!(defaults.mini_window_theme, MiniWindowTheme::Follow);
        assert_eq!(defaults.mini_window_lyric_effect, DesktopLyricEffect::Shadow);
        assert_eq!(defaults.mini_height, 48.0);
        assert_eq!(defaults.mini_backdrop, "acrylic");
        assert_eq!(defaults.mini_appearance, "system");
        assert_eq!(defaults.mini_lyric_effect_name, "shadow");
        assert_eq!(defaults.mini_lyric_text, "Enji Music");
        assert!((defaults.mini_lyric_duration - 8.0).abs() < 1e-6);
        assert_eq!(defaults.mini_lyric_key, "0:-1:Enji Music");

        let mut custom = state_from_settings(&json!({
            "appearance": "Dark",
            "mini_window_blur": false,
            "mini_window_snap": false,
            "mini_window_theme": "Light",
            "mini_window_lyric_effect": "Outline",
        }));
        custom.mini_window = true;
        assert!(!custom.mini_window_snap);
        assert_eq!(custom.mini_backdrop, "solid");
        assert_eq!(custom.mini_appearance, "light");
        assert_eq!(custom.mini_lyric_effect_name, "outline");

        let saved = settings_value(&custom);
        let restored = state_from_settings(&saved);
        // Window open state is intentionally not persisted across launches.
        assert!(!restored.mini_window);
        assert!(!restored.mini_window_blur);
        assert!(!restored.mini_window_snap);
        assert_eq!(restored.mini_window_theme, MiniWindowTheme::Light);
        assert_eq!(restored.mini_window_lyric_effect, DesktopLyricEffect::Outline);
    }

    #[test]
    fn mini_window_derived_height_appearance_lyrics_and_queue() {
        let mut s = state_from_settings(&json!({}));
        s.appearance = Appearance::Dark;
        s.mini_window_theme = MiniWindowTheme::Follow;
        s.mini_volume_open = true;
        sync_mini_derived(&mut s);
        assert_eq!(s.mini_height, 82.0);
        assert_eq!(s.mini_appearance, "dark");

        s.mini_playlist_open = true;
        sync_mini_derived(&mut s);
        assert_eq!(s.mini_height, 382.0);

        s.mini_volume_open = false;
        sync_mini_derived(&mut s);
        assert_eq!(s.mini_height, 348.0);

        // Lyric size & opacity mapping from desktop_style.
        s.desktop_style.primary_size = 10.0;
        s.desktop_style.opacity = 10.0;
        sync_mini_derived(&mut s);
        assert!((s.mini_lyric_size - 11.5).abs() < 1e-6);
        assert!((s.mini_lyric_opacity - 0.35).abs() < 1e-6);

        s.desktop_style.primary_size = 72.0;
        s.desktop_style.opacity = 100.0;
        sync_mini_derived(&mut s);
        assert!((s.mini_lyric_size - 15.5).abs() < 1e-6);
        assert!((s.mini_lyric_opacity - 1.0).abs() < 1e-6);

        // Fallback chain: lyric_now -> title -> "Enji Music".
        let make_song = |index: i64, name: &str| Song {
            id: index + 1,
            index,
            rank: index + 1,
            name: name.into(),
            artists: "Artist".into(),
            artist_list: Vec::new(),
            album: String::new(),
            cover: bern::media::MediaSource::new(""),
            artwork: bern::media::MediaSource::new(""),
            seconds: 180.0,
            duration: "3:00".into(),
            unavailable: false,
            vip: false,
            album_id: 0,
            artist_id: 0,
            file: String::new(),
            plays: 0,
            added: 0,
            place: index,
            downloaded: false,
        };
        s.queue = vec![make_song(0, "First"), make_song(1, "Second")];
        s.queue_at = 1;
        s.current = Some(s.queue[1].clone());
        sync_mini_derived(&mut s);
        assert_eq!(s.mini_lyric_text, "Second");
        assert!(s.mini_has_queue);
        assert_eq!(s.mini_queue.len(), 2);
        assert!(!s.mini_queue[0].alt);
        assert!(!s.mini_queue[0].current);
        assert!(s.mini_queue[1].alt);
        assert!(s.mini_queue[1].current);

        s.current_id = 2;
        s.lyrics = vec![
            enji_protocol::enji::LyricLine {
                key: 0,
                time: 10.0,
                text: "Active lyric line".into(),
                translation: String::new(),
                translated: false,
                current: true,
                word_path: String::new(),
                ruby: String::new(),
                blur: 0.0,
            },
            enji_protocol::enji::LyricLine {
                key: 1,
                time: 14.5,
                text: "Next lyric line".into(),
                translation: String::new(),
                translated: false,
                current: false,
                word_path: String::new(),
                ruby: String::new(),
                blur: 0.0,
            },
        ];
        s.line = 0;
        s.lyric_now = "  Active lyric line  ".into();
        sync_mini_derived(&mut s);
        assert_eq!(s.mini_lyric_text, "Active lyric line");
        assert!((s.mini_lyric_duration - 4.5).abs() < 1e-6);
        assert_eq!(s.mini_lyric_key, "2:0:Active lyric line");
    }
}

#[cfg(test)]
mod font_settings_tests {
    use super::{settings_value, state_from_settings};
    use serde_json::json;

    #[test]
    fn font_settings_persist_and_restore() {
        let defaults = state_from_settings(&json!({}));
        assert!(defaults.ui_font.is_empty());
        assert!(defaults.lyric_font.is_empty());
        assert!(defaults.track_font.is_empty());
        assert!(!defaults.has_custom_fonts);
        assert!(defaults.custom_fonts.is_empty());

        let custom = state_from_settings(&json!({
            "ui_font": "Inter",
            "lyric_font": "LXGW WenKai",
            "track_font": "Noto Serif SC",
            "custom_fonts": [
                { "file": "wenkai.ttf", "families": ["LXGW WenKai"] }
            ]
        }));
        assert_eq!(custom.ui_font, "Inter");
        assert_eq!(custom.lyric_font, "LXGW WenKai");
        assert_eq!(custom.track_font, "Noto Serif SC");
        assert!(custom.has_custom_fonts);
        assert_eq!(custom.custom_fonts.len(), 1);
        assert_eq!(custom.custom_fonts[0].file, "wenkai.ttf");
        assert_eq!(custom.custom_fonts[0].family, "LXGW WenKai");

        let saved = settings_value(&custom);
        let restored = state_from_settings(&saved);
        assert_eq!(restored.ui_font, "Inter");
        assert_eq!(restored.lyric_font, "LXGW WenKai");
        assert_eq!(restored.track_font, "Noto Serif SC");
        assert_eq!(restored.custom_fonts, custom.custom_fonts);
    }

    #[test]
    fn playlist_locate_helpers_cover_streaming_duplicates_and_sorting() {
        use super::{
            HashSet, MediaSource, Playlist, SongOrder, next_match_index, opened_has_current_in,
            playlist_match_indices, playlist_needs_final_sort, tests::song,
        };
        let mut state = super::state_from_settings(&json!({}));
        let empty = HashSet::new();
        assert!(!opened_has_current_in(&state, &empty));

        state.opened = Some(Playlist {
            id: 100,
            name: "Liked".into(),
            cover: MediaSource::new(""),
            detail: String::new(),
            owned: true,
            liked: true,
        });
        state.current_id = 42;
        state.opened_loading = true;
        let outline: HashSet<i64> = [10, 42, 99].into_iter().collect();
        assert!(opened_has_current_in(&state, &outline), "outline hits before first screen arrives");

        state.opened_loading = false;
        state.opened_more = true;
        assert!(opened_has_current_in(&state, &outline), "outline hits while remaining batches stream");
        state.order = SongOrder::Default;
        assert!(!playlist_needs_final_sort(&state));
        state.order = SongOrder::Name;
        assert!(playlist_needs_final_sort(&state), "name order waits until final arrange");
        state.order = SongOrder::Artist;
        assert!(playlist_needs_final_sort(&state), "artist order waits until final arrange");

        state.opened_more = false;
        assert!(!opened_has_current_in(&state, &outline), "finished load relies on opened_songs");

        let mut dup_a = song(0, "a", "x", 0, 0);
        dup_a.id = 42;
        dup_a.index = 2;
        let mut other = song(1, "b", "y", 0, 0);
        other.id = 99;
        other.index = 5;
        let mut dup_b = song(2, "a", "x", 0, 0);
        dup_b.id = 42;
        dup_b.index = 9;
        state.opened_songs = vec![dup_a, other, dup_b];
        assert!(opened_has_current_in(&state, &empty));

        let matches = playlist_match_indices(&state.opened_songs, 42);
        assert_eq!(matches, vec![2, 9]);
        assert_eq!(next_match_index(&matches, None), 2);
        assert_eq!(next_match_index(&matches, Some(2)), 9);
        assert_eq!(next_match_index(&matches, Some(9)), 2, "wraps back to the first match");
    }

    #[test]
    fn lyric_display_settings_round_trip_and_step_within_bounds() {
        use super::{
            lyric_metrics, settings_value, state_from_settings, step_lyric_size, LyricAlign,
            LyricSize,
        };
        let defaults = state_from_settings(&json!({}));
        assert_eq!(defaults.lyric_size, LyricSize::Standard);
        assert_eq!(defaults.lyric_align, LyricAlign::Leading);
        assert_eq!(defaults.lyric_metrics.desktop_current, 32);
        assert_eq!(defaults.lyric_metrics.compact_current, 26);

        assert_eq!(step_lyric_size(&LyricSize::ExtraSmall, false), LyricSize::ExtraSmall);
        assert_eq!(step_lyric_size(&LyricSize::ExtraSmall, true), LyricSize::Small);
        assert_eq!(step_lyric_size(&LyricSize::Standard, true), LyricSize::Large);
        assert_eq!(step_lyric_size(&LyricSize::ExtraLarge, true), LyricSize::ExtraLarge);
        assert_eq!(step_lyric_size(&LyricSize::ExtraLarge, false), LyricSize::Large);

        let mut custom = defaults;
        custom.lyric_size = LyricSize::Large;
        custom.lyric_align = LyricAlign::Center;
        custom.lyric_metrics = lyric_metrics(&custom.lyric_size);
        let saved = settings_value(&custom);
        let restored = state_from_settings(&saved);
        assert_eq!(restored.lyric_size, LyricSize::Large);
        assert_eq!(restored.lyric_align, LyricAlign::Center);
        assert_eq!(restored.lyric_metrics.desktop_current, 37);
        assert_eq!(restored.lyric_metrics.padding_y, 11);
    }
}

#[cfg(test)]
mod sleep_timer_tests {
    use super::{format_sleep_countdown, parse_sleep_timer_minutes, state_from_settings};
    use serde_json::json;

    #[test]
    fn countdown_formatting_switches_between_mm_ss_and_h_mm_ss() {
        assert_eq!(format_sleep_countdown(0), "0:00");
        assert_eq!(format_sleep_countdown(5), "0:05");
        assert_eq!(format_sleep_countdown(59), "0:59");
        assert_eq!(format_sleep_countdown(60), "1:00");
        assert_eq!(format_sleep_countdown(899), "14:59");
        assert_eq!(format_sleep_countdown(900), "15:00");
        assert_eq!(format_sleep_countdown(3599), "59:59");
        assert_eq!(format_sleep_countdown(3600), "1:00:00");
        assert_eq!(format_sleep_countdown(3661), "1:01:01");
        assert_eq!(format_sleep_countdown(3900), "1:05:00");
        assert_eq!(format_sleep_countdown(480 * 60), "8:00:00");
    }

    #[test]
    fn custom_minutes_parsing_enforces_bounds_and_integers() {
        assert_eq!(parse_sleep_timer_minutes("1"), Ok(1));
        assert_eq!(parse_sleep_timer_minutes(" 20 "), Ok(20));
        assert_eq!(parse_sleep_timer_minutes("480"), Ok(480));

        assert!(parse_sleep_timer_minutes("0").is_err());
        assert!(parse_sleep_timer_minutes("-5").is_err());
        assert!(parse_sleep_timer_minutes("481").is_err());
        assert!(parse_sleep_timer_minutes("999").is_err());
        assert!(parse_sleep_timer_minutes("").is_err());
        assert!(parse_sleep_timer_minutes("   ").is_err());
        assert!(parse_sleep_timer_minutes("abc").is_err());
        assert!(parse_sleep_timer_minutes("15.5").is_err());
    }

    #[test]
    fn sleep_timer_defaults_are_inactive() {
        let state = state_from_settings(&json!({}));
        assert!(!state.sleep_timer_active);
        assert!(!state.sleep_timer_end_of_track);
        assert_eq!(state.sleep_timer_minutes, 0);
        assert!(state.sleep_timer_countdown.is_empty());
    }
}

#[cfg(test)]
mod seek_sync_tests {
    use super::*;
    use crate::audio::{Audio, AudioProbe, Status};
    use crate::lyrics::{Line, Word};

    struct LiveResetGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl LiveResetGuard {
        fn lock() -> Self {
            let guard = crate::live_test_lock();
            enji_kit::live::update(|live| {
                live.progress = 0.0;
                live.elapsed = "0:00".into();
                live.lit = -1.0;
                live.clock = 0.0;
                live.since = 0.0;
            });
            Self(guard)
        }
    }

    impl Drop for LiveResetGuard {
        fn drop(&mut self) {
            enji_kit::live::update(|live| {
                live.progress = 0.0;
                live.elapsed = "0:00".into();
                live.lit = -1.0;
                live.clock = 0.0;
                live.since = 0.0;
            });
        }
    }

    fn lyric_line(time: f64, text: &str, timed: bool) -> Line {
        let words = if timed {
            vec![Word { time, length: 2.0, end: text.chars().count() }]
        } else {
            Vec::new()
        };
        Line {
            time,
            text: text.into(),
            translation: None,
            ruby: Vec::new(),
            words,
        }
    }

    fn make_worker(
        song_id: i64,
        seconds: f64,
        lines: Vec<Line>,
        paused: bool,
        position: f64,
        left_at: Option<f64>,
    ) -> (Worker, AudioProbe, mpsc::UnboundedReceiver<Job>) {
        let (jobs, rx) = mpsc::unbounded_channel();
        let (audio, probe) = Audio::stub();
        let mut state = state_from_settings(&serde_json::json!({
            "netease": false,
            "desktop_lyrics": false,
            "speaker_lyrics": false,
            "report_listening": false,
            "word_lyrics": true,
        }));
        let song = Song {
            id: song_id,
            index: 0,
            rank: 1,
            name: "Track".into(),
            artists: "Artist".into(),
            artist_list: Vec::new(),
            album: String::new(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds,
            duration: convert::clock(seconds),
            unavailable: false,
            vip: false,
            album_id: 0,
            artist_id: 0,
            file: String::new(),
            plays: 0,
            added: 0,
            place: 0,
            downloaded: false,
        };
        let shown = shown_lines(&lines);
        let initial_line = line_at(&lines, position);
        state.current = Some(song.clone());
        state.current_id = song.id;
        state.playing = !paused;
        state.has_lyrics = !shown.is_empty();
        state.lyrics = shown;
        state.line = initial_line;
        dress(&mut state.lyrics, initial_line, false);
        sung(&mut state);
        state.scroll_to = initial_line;
        state.scroll_tick = 1;

        let shared = Shared {
            state: Arc::new(Mutex::new(SharedState::new(state))),
            waker: None,
            changed: Arc::new(AtomicBool::new(false)),
        };

        let worker = Worker {
            http: OnceLock::new(),
            jobs,
            shared,
            audio,
            normalization: Normalization::empty(),
            queue_revision: 0,
            lyrics_revision: 0,
            menu_playback: None,
            uid: 0,
            accounts: accounts::AccountVault::default(),
            adding_account: false,
            profile_gender: 0,
            profile_birthday: 0,
            profile_province: 0,
            profile_city: 0,
            signing_in: None,
            queue: vec![song],
            at: 0,
            token: 1,
            counted: 0,
            failures: 0,
            lines,
            position,
            paused,
            stream: None,
            local_reader: None,
            local_reader_tx: None,
            scrolling: false,
            scrolled_at: Instant::now(),
            shuffle: Shuffle::default(),
            play_next_count: 0,
            comments_for: 0,
            comments_page: 0,
            details_for: 0,
            comments_generation: 0,
            details_generation: 0,
            album_comments_for: 0,
            album_comments_page: 0,
            album_comments_generation: 0,
            album_sub_generation: 0,
            liked: HashSet::new(),
            local_playlists: crate::playlists::LocalPlaylists::default(),
            unmuted: 80.0,
            library: local::Library::default(),
            downloaded: downloads::Index::default(),
            now_artwork: None,
            speaker_shown: None,
            plugins: plugins::Plugins::default(),
            enabled_plugins: Vec::new(),
            desktop_save_after: None,
            listings: Vec::new(),
            plugin_overlays: HashSet::new(),
            desktop_lyric_colors: Vec::new(),
            beats_told: 0,
            plugins_heard: Instant::now(),
            plugins_framed: Instant::now(),
            plugins_started: Instant::now(),
            taskbar_light: false,
            taskbar_theme_checked: Instant::now(),
            history: Vec::new(),
            listens: listens::Listens::default(),
            top_all: Vec::new(),
            top_week: Vec::new(),
            report_urls: HashMap::new(),
            resume: resume::Resume::default(),
            left_at,
            start_at: None,
            queue_list: 0,
            reported_at: Instant::now(),
            before_heart: None,
            heart_asking: false,
            heart_filled: false,
            heart_pending: None,
            fm_asking: false,
            fm_starting: false,
            fm_waiting: false,
            fm_on_start_due: false,
            seeking: None,
            room: None,
            room_reports: None,
            room_reading: false,
            following: false,
            room_pending: None,
            room_song_ended: None,
            play_opened: None,
            daily: Vec::new(),
            results: Vec::new(),
            local_results: Vec::new(),
            details: DetailStacks::default(),
            on_library_page: false,
            base_is_default_library: false,
            default_library_bg_failed: None,
            auto_matching: false,
            scanning: false,
            scan_again: false,
            shown_at: Instant::now(),
            kept: Arc::new(Mutex::new(playlist::PlaylistLru::default())),
            open_task: None,
            open_generation: 0,
            open_incomplete: None,
            opened_track_ids: HashSet::new(),
            pending_playlist_locate: None,
            last_playlist_locate: None,
            dirty_playlists: HashSet::new(),
            web_ui_observed: (bern::web_ui::available(), bern::web_ui::status()),
            mini_opening_until: None,
            main_window_open: false,
            active_toast: None,
            system_fonts: Vec::new(),
            system_fonts_loaded: true,
            system_fonts_loading: false,
            ui_lang_observed: bern::platform::ui_language(),
            sleep_timer: SleepTimer::Off,
            library_loaded: true,
            initial_rescan_done: true,
            downloaded_loaded: true,
            history_loaded: true,
            listens_loaded: true,
            now_playing_active: false,
            left_lyrics_pending: false,
            left_panel_pending: false,
            queue_covers_pending: false,
            account_sync_pending: false,
            playlists_pending: false,
            playlists_requested: false,
            update_release: None,
            update_downloaded_path: None,
            update_download_cancel: None,
            update_download_gen: 0,
        };
        enji_kit::live::update(|live| {
            live.progress = progress_at(position, seconds);
            live.elapsed = convert::clock(position);
            live.lit = worker.lit_of(initial_line);
            live.clock = position;
            live.since = 0.0;
        });
        (worker, probe, rx)
    }

    #[test]
    fn paused_seek_updates_live_progress_elapsed_and_lyrics_immediately_and_survives_tick() {
        let _live = LiveResetGuard::lock();
        let lines = vec![
            lyric_line(0.0, "Line 0", true),
            lyric_line(30.0, "Line 1", true),
            lyric_line(120.0, "Line 2", true),
        ];
        // Track was playing, paused at 15s (`left_at == None`).
        let (mut worker, probe, _rx) = make_worker(42, 200.0, lines, true, 15.0, None);
        probe.set_status(Status { position: 15.0, playing: false, ..Status::default() });

        // Seek while paused to 75% (150s, past play-count threshold).
        worker.handle(Job::Seek(0.75));

        assert_eq!(probe.take_seeks(), vec![150.0]);
        assert!((worker.position - 150.0).abs() < 1e-9);
        assert!(worker.seeking.is_some());
        assert_eq!(worker.counted, 0, "seeking while paused must not count a play");

        let live = enji_kit::live::read(|l| l.clone());
        assert_eq!(live.progress, progress_at(150.0, 200.0));
        assert_eq!(live.elapsed, "2:30");
        assert_eq!(live.lit, 0.0);
        assert_eq!(live.clock, 150.0);
        assert_eq!(live.since, 0.0);

        let (line, lyric_now, scroll_to, scroll_tick) =
            worker.shared.read(|s| (s.line, s.lyric_now.clone(), s.scroll_to, s.scroll_tick));
        assert_eq!(line, 2);
        assert_eq!(lyric_now, "Line 2");
        assert_eq!(scroll_to, 2);
        assert_eq!(scroll_tick, 2);

        // Audio thread reports arrival at the exact seek target while still paused.
        // Previously, `tick()` cleared `seeking` and early-returned leaving stale `live` values.
        probe.set_status(Status { position: 150.0, playing: false, ..Status::default() });
        worker.tick();

        assert!(worker.seeking.is_none());
        assert_eq!(worker.counted, 0);
        let live_after = enji_kit::live::read(|l| l.clone());
        assert_eq!(live_after.progress, progress_at(150.0, 200.0));
        assert_eq!(live_after.elapsed, "2:30");
        assert_eq!(live_after.clock, 150.0);
        assert_eq!(live_after.since, 0.0);

        // Seeking within the same lyric line while paused still updates progress, elapsed, and clock.
        worker.handle(Job::Seek(0.8)); // 160s, still Line 2
        let live_same_line = enji_kit::live::read(|l| l.clone());
        assert_eq!(live_same_line.progress, progress_at(160.0, 200.0));
        assert_eq!(live_same_line.elapsed, "2:40");
        assert_eq!(live_same_line.clock, 160.0);
        assert_eq!(live_same_line.since, 0.0);
        assert_eq!(worker.shared.read(|s| s.line), 2);

        // If decoder settles slightly off target (>= 0.05s) while paused, `tick()` reconciles
        // position without counting a play.
        probe.set_status(Status { position: 160.2, playing: false, ..Status::default() });
        worker.tick();
        assert_eq!(worker.counted, 0, "paused decoder settlement must not count a play");
        let live_settled = enji_kit::live::read(|l| l.clone());
        assert_eq!(live_settled.progress, progress_at(160.2, 200.0));
        assert_eq!(live_settled.elapsed, "2:40");
    }

    #[test]
    fn playing_seek_does_not_bounce_back_before_audio_arrives() {
        let _live = LiveResetGuard::lock();
        let lines = vec![
            lyric_line(0.0, "Line 0", true),
            lyric_line(40.0, "Line 1", true),
            lyric_line(80.0, "Line 2", true),
        ];
        let (mut worker, probe, _rx) = make_worker(0, 200.0, lines, false, 10.0, None);
        probe.set_status(Status { position: 10.0, playing: true, ..Status::default() });

        worker.handle(Job::Seek(0.45)); // 90s (Line 2)
        assert_eq!(probe.take_seeks(), vec![90.0]);
        assert_eq!(enji_kit::live::read(|l| l.elapsed.clone()), "1:30");
        assert_eq!(enji_kit::live::read(|l| l.clock), 90.0);
        assert_eq!(enji_kit::live::read(|l| l.since), 0.0);
        assert_eq!(worker.shared.read(|s| s.line), 2);

        // Before the audio thread finishes seeking, it still reports the old position (10.2s).
        // Neither `tick()` nor `word_tick()` may bounce `live` back to 10.2s.
        probe.set_status(Status { position: 10.2, playing: true, ..Status::default() });
        worker.word_tick();
        worker.tick();
        assert!(worker.seeking.is_some());
        assert_eq!(enji_kit::live::read(|l| l.elapsed.clone()), "1:30");
        assert_eq!(enji_kit::live::read(|l| l.clock), 90.0);
        assert_eq!(worker.shared.read(|s| s.line), 2);

        // Once audio arrives at 90.1s while playing, `word_tick()` resumes the word clock
        // and `tick()` clears `seeking` and advances smoothly.
        probe.set_status(Status { position: 90.1, playing: true, ..Status::default() });
        worker.word_tick();
        let live_word = enji_kit::live::read(|l| l.clone());
        assert!((live_word.clock - 90.1).abs() < 1e-9);
        assert!(live_word.since > 0.0);

        worker.tick();
        assert!(worker.seeking.is_none());
        assert!((worker.position - 90.1).abs() < 1e-9);
        assert_eq!(enji_kit::live::read(|l| l.elapsed.clone()), "1:30");
    }

    #[test]
    fn seek_line_updates_live_and_exact_target_line_when_paused_and_playing() {
        let _live = LiveResetGuard::lock();
        // Line 1 and Line 2 are closer than 0.25s: clicking Line 1 must stay on Line 1.
        let lines = vec![
            lyric_line(0.0, "Intro", false),
            lyric_line(50.0, "Chorus A", true),
            lyric_line(50.1, "Chorus B", false),
        ];
        let (mut worker, probe, _rx) = make_worker(0, 200.0, lines, true, 5.0, None);
        worker.shared.update_lyrics_line(|s| s.browsing = true);
        worker.scrolling = true;

        worker.handle(Job::SeekLine(1));

        assert_eq!(probe.take_seeks(), vec![50.0]);
        assert!(!worker.paused, "SeekLine from paused resumes playback");
        assert!(!worker.scrolling);
        let (line, browsing, playing, lyric_now) =
            worker.shared.read(|s| (s.line, s.browsing, s.playing, s.lyric_now.clone()));
        assert_eq!(line, 1);
        assert!(!browsing);
        assert!(playing);
        assert_eq!(lyric_now, "Chorus A");

        let live = enji_kit::live::read(|l| l.clone());
        assert_eq!(live.progress, progress_at(50.0, 200.0));
        assert_eq!(live.elapsed, "0:50");
        assert_eq!(live.lit, 0.0, "lit must match the explicit chosen line (Line 1)");
        assert_eq!(live.clock, 50.0);
    }

    #[test]
    fn paused_previous_and_left_at_seek_sync_progress_and_lyrics() {
        let _live = LiveResetGuard::lock();
        let lines = vec![
            lyric_line(0.0, "Start", false),
            lyric_line(40.0, "Middle", false),
            lyric_line(100.0, "End", false),
        ];

        // Paused track past 3s: Job::Previous seeks back to 0:00 and syncs live + lyrics.
        let (mut worker, probe, _rx) = make_worker(0, 200.0, lines.clone(), true, 60.0, None);
        assert_eq!(worker.shared.read(|s| s.line), 1);
        worker.handle(Job::Previous);
        assert_eq!(probe.take_seeks(), vec![0.0]);
        assert_eq!(enji_kit::live::read(|l| l.progress), 0.0);
        assert_eq!(enji_kit::live::read(|l| l.elapsed.clone()), "0:00");
        assert_eq!(worker.shared.read(|s| s.line), 0);

        // Unloaded resumed track (`left_at == Some(...)`): Job::Seek syncs live + lyrics too.
        let (mut left_worker, _left_probe, _left_rx) =
            make_worker(0, 200.0, lines, true, 10.0, Some(10.0));
        left_worker.handle(Job::Seek(0.6)); // 120s (Line 2)
        assert_eq!(left_worker.left_at, Some(120.0));
        assert_eq!(enji_kit::live::read(|l| l.progress), progress_at(120.0, 200.0));
        assert_eq!(enji_kit::live::read(|l| l.elapsed.clone()), "2:00");
        assert_eq!(left_worker.shared.read(|s| s.line), 2);
    }

    #[test]
    fn default_library_playlist_stays_ready_across_tab_switches_and_overlays() {
        let _live = LiveResetGuard::lock();
        let _rt = enji_kit::runtime().enter();
        let (mut worker, _probe, _rx) = make_worker(0, 200.0, Vec::new(), true, 0.0, None);
        worker.uid = 7;
        worker.shared.update(|s| {
            s.netease = true;
            s.login = Login::In;
            s.default_playlist = 101;
        });

        // Off-Library launch preloads the default playlist in the background.
        worker.ensure_background_default_library();
        assert!(worker.base_is_default_library);
        assert_eq!(worker.open_incomplete, Some(101));
        assert_eq!(
            worker.shared.read(|s| (
                s.detail.clone(),
                s.detail_default_library,
                s.library_page_active,
                s.opened.as_ref().map(|p| p.id),
            )),
            (Detail::Playlist, true, false, Some(101)),
        );

        // Switching to Library keeps the in-flight default playlist without closing it.
        let gen_before = worker.open_generation;
        worker.handle(Job::PageChanged(true));
        assert_eq!(worker.open_generation, gen_before);
        assert!(worker.shared.read(|s| s.detail_default_library && s.library_page_active));

        // Backing out inside Library shows the Library overview instead of forcing reopen.
        worker.handle(Job::Back);
        assert!(!worker.base_is_default_library);
        assert_eq!(
            worker.shared.read(|s| (s.detail.clone(), s.detail_default_library, s.library_page_active)),
            (Detail::Page, false, true),
        );

        // Leaving Library re-arms the background default playlist for the next visit.
        worker.handle(Job::PageChanged(false));
        assert!(worker.base_is_default_library);
        assert_eq!(
            worker.shared.read(|s| (
                s.detail.clone(),
                s.detail_default_library,
                s.library_page_active,
                s.opened.as_ref().map(|p| p.id),
            )),
            (Detail::Playlist, true, false, Some(101)),
        );

        // Opening and closing the search overlay off-Library must keep detail_default_library intact.
        worker.handle(Job::SetDetailOverlay(true));
        worker.push(Detail::Album, 88);
        assert!(worker.base_is_default_library);
        assert!(worker.shared.read(|s| s.detail_default_library));
        worker.handle(Job::SetDetailOverlay(false));
        assert!(worker.base_is_default_library);
        assert_eq!(
            worker.shared.read(|s| (s.detail.clone(), s.detail_default_library, s.overlay_detail.clone())),
            (Detail::Playlist, true, Detail::Page),
        );

        // Opening a detail on another tab replaces the background default; backing out restores it.
        worker.push(Detail::Album, 99);
        assert!(!worker.base_is_default_library);
        assert_eq!(
            worker.shared.read(|s| (s.detail.clone(), s.detail_default_library)),
            (Detail::Album, false),
        );
        worker.handle(Job::Back);
        assert!(worker.base_is_default_library);
        assert_eq!(
            worker.shared.read(|s| (
                s.detail.clone(),
                s.detail_default_library,
                s.opened.as_ref().map(|p| p.id),
            )),
            (Detail::Playlist, true, Some(101)),
        );

        // Background preload failure off-Library stays silent and retries on entering Library.
        let failed_gen = worker.open_generation;
        worker.handle(Job::PlaylistFailed {
            id: 101,
            generation: failed_gen,
            message: "offline".into(),
        });
        assert_eq!(worker.default_library_bg_failed, Some(101));
        assert!(!worker.shared.read(|s| s.has_error));
        worker.handle(Job::PageChanged(true));
        assert_eq!(worker.default_library_bg_failed, None);
        assert!(worker.open_generation > failed_gen);

        worker.cancel_open();
    }

    #[test]
    fn saved_albums_refresh_guards_account_and_updates_state() {
        let _live = LiveResetGuard::lock();
        let (mut worker, _probe, _rx) = make_worker(0, 200.0, Vec::new(), true, 0.0, None);
        worker.uid = 7;
        worker.shared.update(|s| {
            s.netease = true;
            s.login = Login::In;
        });

        let sample = Album {
            id: 18905,
            name: "叶惠美".into(),
            cover: MediaSource::new(""),
            detail: "周杰伦 · 11 首".into(),
            artist_id: 6452,
        };

        // Results for a different account must be ignored.
        worker.handle(Job::AlbumsRefreshed {
            uid: 99,
            albums: vec![sample.clone()],
        });
        assert!(worker.shared.read(|s| !s.has_collected_albums && s.collected_albums.is_empty()));

        // Results for the active account populate state.
        worker.handle(Job::AlbumsRefreshed {
            uid: 7,
            albums: vec![sample.clone()],
        });
        assert!(worker.shared.read(|s| {
            s.has_collected_albums
                && s.collected_albums.len() == 1
                && s.collected_albums[0].id == sample.id
        }));

        // An empty refresh clears the section flag and list.
        worker.handle(Job::AlbumsRefreshed {
            uid: 7,
            albums: Vec::new(),
        });
        assert!(worker.shared.read(|s| !s.has_collected_albums && s.collected_albums.is_empty()));

        // Results arriving after sign-out are ignored.
        worker.shared.update(|s| s.login = Login::Out);
        worker.handle(Job::AlbumsRefreshed {
            uid: 7,
            albums: vec![sample],
        });
        assert!(worker.shared.read(|s| !s.has_collected_albums && s.collected_albums.is_empty()));
    }

    #[test]
    fn album_subscribe_guards_login_and_rolls_back_on_failure() {
        let _live = LiveResetGuard::lock();
        let (mut worker, _probe, _rx) = make_worker(0, 200.0, Vec::new(), true, 0.0, None);
        worker.uid = 7;
        worker.shared.update(|s| {
            s.netease = true;
            s.login = Login::Out;
            s.album = Some(Album {
                id: 500,
                name: "Test Album".into(),
                cover: MediaSource::new(""),
                detail: String::new(),
                artist_id: 10,
            });
        });

        // Signed-out toggle is rejected with an error toast.
        worker.handle(Job::ToggleAlbumSubscribe);
        assert!(worker.shared.read(|s| !s.album_subscribed && !s.album_sub_busy && s.has_error));

        // Signed-in failure rolls back optimistic state for matching generation.
        worker.shared.update(|s| {
            s.login = Login::In;
            s.has_error = false;
            s.album_subscribed = true;
            s.album_sub_busy = true;
        });
        worker.album_sub_generation = 3;
        worker.handle(Job::AlbumSubFinished {
            id: 500,
            generation: 2,
            want: true,
            ok: false,
            message: Some("stale".into()),
        });
        assert!(worker.shared.read(|s| s.album_subscribed && s.album_sub_busy));

        worker.handle(Job::AlbumSubFinished {
            id: 500,
            generation: 3,
            want: true,
            ok: false,
            message: Some("network error".into()),
        });
        assert!(worker.shared.read(|s| !s.album_subscribed && !s.album_sub_busy && s.has_error));
    }

    #[test]
    fn album_comments_paginate_stay_isolated_and_close_on_leave() {
        let _live = LiveResetGuard::lock();
        let (mut worker, _probe, _rx) = make_worker(100, 200.0, Vec::new(), true, 0.0, None);
        worker.shared.update(|s| {
            s.netease = true;
            s.comments = vec![enji_protocol::enji::Comment {
                id: 1,
                user: "Track User".into(),
                avatar: MediaSource::new(""),
                content: "Song comment".into(),
                likes: "5".into(),
                time: "2026-01-01".into(),
            }];
            s.comments_total = 1;
            s.album = Some(Album {
                id: 777,
                name: "Album".into(),
                cover: MediaSource::new(""),
                detail: String::new(),
                artist_id: 10,
            });
            s.album_comments_open = true;
            s.album_comments_loading = true;
        });
        worker.album_comments_for = 777;
        worker.album_comments_generation = 4;

        // Stale generation is ignored.
        worker.handle(Job::AlbumCommentsLoaded {
            album: 777,
            generation: 3,
            page: 1,
            result: Ok(json!({
                "totalCount": 1,
                "hasMore": false,
                "comments": [{ "commentId": 99, "content": "stale", "user": { "nickname": "X" } }]
            })),
        });
        assert!(worker.shared.read(|s| s.album_comments.is_empty() && s.album_comments_loading));

        // Page 1 and page 2 append cleanly without touching song comments.
        worker.handle(Job::AlbumCommentsLoaded {
            album: 777,
            generation: 4,
            page: 1,
            result: Ok(json!({
                "totalCount": 2,
                "hasMore": true,
                "comments": [{ "commentId": 10, "content": "First", "user": { "nickname": "A" }, "likedCount": 3, "timeStr": "昨天" }]
            })),
        });
        worker.handle(Job::AlbumCommentsLoaded {
            album: 777,
            generation: 4,
            page: 2,
            result: Ok(json!({
                "totalCount": 2,
                "hasMore": false,
                "comments": [{ "commentId": 11, "content": "Second", "user": { "nickname": "B" }, "likedCount": 1, "timeStr": "今天" }]
            })),
        });
        assert!(worker.shared.read(|s| {
            s.album_comments.len() == 2
                && s.album_has_comments
                && s.album_comments_total == 2
                && !s.album_comments_more
                && !s.album_comments_loading
                && s.comments.len() == 1
                && s.comments[0].id == 1
        }));

        // Navigating away from the album closes the comments modal.
        worker.push(Detail::Artist, 42);
        assert!(worker.shared.read(|s| !s.album_comments_open));
    }

    #[test]
    fn artist_navigation_opens_single_directly_and_picker_for_multiple() {
        let _live = LiveResetGuard::lock();
        let (mut worker, _probe, _rx) = make_worker(100, 200.0, Vec::new(), true, 0.0, None);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _guard = rt.enter();

        worker.shared.update(|s| s.netease = true);

        // Non-positive ids are ignored without bumping navigation tick.
        worker.handle(Job::OpenAlbum(0));
        worker.handle(Job::OpenArtist(-5));
        assert_eq!(worker.shared.read(|s| (s.detail.clone(), s.detail_nav_tick)), (Detail::Page, 0));

        // Legacy song with empty `artist_list` falls back to `artist_id` and opens directly.
        worker.shared.update(|s| {
            if let Some(song) = s.current.as_mut() {
                song.artists = "Solo".into();
                song.artist_id = 88;
                song.artist_list.clear();
            }
        });
        worker.handle(Job::OpenCurrentArtists);
        assert_eq!(
            worker.shared.read(|s| (
                s.detail.clone(),
                s.artist.as_ref().map(|a| a.id),
                s.artist_picker_open,
                s.detail_nav_tick,
            )),
            (Detail::Artist, Some(88), false, 1),
        );

        // Multi-artist song opens the picker modal with deduplicated entries.
        worker.shared.update(|s| {
            if let Some(song) = s.current.as_mut() {
                song.artists = "A / B".into();
                song.artist_id = 101;
                song.artist_list = vec![
                    SongArtist { id: 101, name: "A".into() },
                    SongArtist { id: 0, name: "Unknown".into() },
                    SongArtist { id: 101, name: "A dup".into() },
                    SongArtist { id: 202, name: "B".into() },
                ];
            }
        });
        worker.handle(Job::OpenCurrentArtists);
        assert!(worker.shared.read(|s| {
            s.artist_picker_open
                && s.artist_picker_items.len() == 2
                && s.artist_picker_items[0].id == 101
                && s.artist_picker_items[1].id == 202
                && s.detail_nav_tick == 1
        }));

        // Picking an artist closes the picker, opens their page and bumps `detail_nav_tick`.
        worker.handle(Job::PickArtist(202));
        assert_eq!(
            worker.shared.read(|s| (
                s.artist_picker_open,
                s.artist.as_ref().map(|a| a.id),
                s.detail_nav_tick,
            )),
            (false, Some(202), 2),
        );

        // DetailsLoaded preserves full multi-artist display text and navigable ids.
        worker.shared.update(|s| {
            s.panel = Panel::Details;
            s.details_enabled = true;
            s.current_id = 100;
        });
        worker.details_generation = 1;
        worker.handle(Job::DetailsLoaded {
            song: 100,
            generation: 1,
            album: json!({ "id": 303, "name": "Disk" }),
            artist: json!({ "id": 101, "name": "A" }),
            album_id: 303,
            artist_id: 101,
            song_artists: vec![
                SongArtist { id: 101, name: "A".into() },
                SongArtist { id: 202, name: "B".into() },
            ],
            song_artists_text: "A / B".into(),
        });
        assert!(worker.shared.read(|s| {
            let d = s.details.as_ref().unwrap();
            d.album_id == 303 && d.artist_id == 101 && d.artist == "A / B" && d.artists.len() == 2
        }));
        worker.handle(Job::OpenDetailArtists);
        assert!(worker.shared.read(|s| s.artist_picker_open && s.artist_picker_items.len() == 2));
    }

    #[test]
    fn transient_toasts_expire_and_clear_on_main_window_close() {
        let (mut worker, _probe, _rx) = make_worker(1, 200.0, Vec::new(), true, 0.0, None);
        let t0 = Instant::now();

        // Notice stays visible until TOAST_TTL, then clears so reopening `main`
        // cannot replay it.
        worker.shared.tell("已复制外部 AI 提示词");
        worker.sync_transient_notices_at(t0, true);
        assert!(worker.shared.read(|s| s.has_notice));
        worker.sync_transient_notices_at(t0 + TOAST_TTL - Duration::from_millis(1), true);
        assert!(worker.shared.read(|s| s.has_notice));
        worker.sync_transient_notices_at(t0 + TOAST_TTL, true);
        assert!(worker.shared.read(|s| !s.has_notice));

        // A newer notice supersedes the earlier one and gets a fresh TTL.
        worker.shared.tell("first");
        worker.sync_transient_notices_at(t0, true);
        let first_key = worker.shared.read(|s| s.notice_key);
        worker.shared.tell("second");
        worker.shared.clear_toast(Some(ActiveToast::Notice(first_key)));
        assert!(worker.shared.read(|s| s.has_notice && s.notice == "second"));
        worker.sync_transient_notices_at(t0 + Duration::from_secs(2), true);
        assert!(worker.shared.read(|s| s.has_notice));
        worker.sync_transient_notices_at(t0 + Duration::from_secs(2) + TOAST_TTL, true);
        assert!(worker.shared.read(|s| !s.has_notice));

        // Closing the `main` window (e.g. minimized to tray) clears active
        // notice, error, and shortcut_notice immediately even before TOAST_TTL.
        worker.shared.tell("已复制外部 AI 提示词");
        worker.sync_transient_notices_at(t0, true);
        worker.sync_transient_notices_at(t0 + Duration::from_millis(500), false);
        assert!(worker.shared.read(|s| !s.has_notice));

        worker.sync_transient_notices_at(t0 + Duration::from_secs(1), true);
        worker.shared.fail("boom");
        worker.sync_transient_notices_at(t0 + Duration::from_secs(1), true);
        worker.sync_transient_notices_at(t0 + Duration::from_millis(1200), false);
        assert!(worker.shared.read(|s| !s.has_error));

        worker.sync_transient_notices_at(t0 + Duration::from_secs(2), true);
        worker.shared.update_scalars(|s| {
            keys::push_notice(s, ShortcutNotice::Reset);
        });
        worker.sync_transient_notices_at(t0 + Duration::from_secs(2), true);
        worker.sync_transient_notices_at(t0 + Duration::from_millis(2200), false);
        assert!(worker.shared.read(|s| s.shortcut_notice.is_none()));

        // Staying closed (false -> false, as in headless unit tests) does not
        // prematurely clear a notice before TOAST_TTL.
        worker.shared.fail("headless");
        worker.sync_transient_notices_at(t0 + Duration::from_secs(3), false);
        assert!(worker.shared.read(|s| s.has_error));
        worker.sync_transient_notices_at(t0 + Duration::from_secs(3) + TOAST_TTL, false);
        assert!(worker.shared.read(|s| !s.has_error));
    }

    #[test]
    fn dislike_guards_netease_login_local_and_fm_boundary() {
        let (mut worker, _probe, _rx) = make_worker(42, 200.0, Vec::new(), true, 0.0, None);
        worker.uid = 1001;
        worker.shared.update(|s| {
            s.netease = false;
            s.login = Login::In;
        });
        worker.dislike_current();
        assert_eq!(worker.shared.read(|s| s.error.clone()), "网易云音乐已在设置中关闭");
        assert_eq!(worker.queue.len(), 1);

        worker.shared.update(|s| {
            s.netease = true;
            s.login = Login::Out;
            s.error.clear();
        });
        worker.dislike_current();
        assert_eq!(worker.shared.read(|s| s.error.clone()), "登录后才能标为不喜欢");
        assert_eq!(worker.queue.len(), 1);

        worker.uid = 0;
        worker.shared.update(|s| {
            s.login = Login::In;
            s.error.clear();
        });
        worker.dislike_current();
        assert_eq!(worker.shared.read(|s| s.error.clone()), "登录后才能标为不喜欢");
        assert_eq!(worker.queue.len(), 1);

        // Local song cannot be disliked.
        worker.uid = 1001;
        worker.queue[0].id = -1;
        worker.shared.update(|s| s.error.clear());
        worker.dislike_current();
        assert_eq!(worker.shared.read(|s| s.error.clone()), "本地歌曲不支持标为不喜欢");
        assert_eq!(worker.queue.len(), 1);

        // fm_dislike is a no-op outside FM mode.
        worker.shared.update(|s| {
            s.fm = false;
            s.error.clear();
        });
        worker.fm_dislike();
        assert_eq!(worker.shared.read(|s| s.error.clone()), "");
        assert_eq!(worker.queue.len(), 1);
    }

    #[test]
    fn remove_current_from_queue_handles_single_linear_play_next_and_shuffle() {
        // Single-track queue clears completely.
        let (mut worker, _probe, _rx) = make_worker(42, 200.0, Vec::new(), false, 10.0, None);
        worker.remove_current_and_advance();
        assert!(worker.queue.is_empty());
        assert!(worker.shared.read(|s| s.current.is_none() && s.current_id == 0 && !s.playing));

        // Linear removal in middle and at tail wraps cleanly without repeating removed song.
        let mut q = vec![10, 20, 30];
        let mut play_next = 0;
        let mut shuffle = Shuffle::default();
        assert_eq!(remove_current_from_queue(&mut q, 1, &mut play_next, false, &mut shuffle), Some(1));
        assert_eq!(q, vec![10, 30]);
        assert_eq!(remove_current_from_queue(&mut q, 1, &mut play_next, false, &mut shuffle), Some(0));
        assert_eq!(q, vec![10]);
        assert_eq!(remove_current_from_queue(&mut q, 0, &mut play_next, false, &mut shuffle), None);
        assert!(q.is_empty());

        // Pending Play Next items remain right after the new current track.
        let mut q = vec!["A", "P1", "P2", "B"];
        let mut play_next = 2;
        assert_eq!(remove_current_from_queue(&mut q, 0, &mut play_next, false, &mut shuffle), Some(0));
        assert_eq!(q, vec!["P1", "P2", "B"]);
        assert_eq!(play_next, 1);

        // Shuffle picks the next shuffled track and maps its shifted index.
        let mut q = vec!["A", "B", "C", "D"];
        let mut play_next = 0;
        let mut shuffle = Shuffle { order: vec![3, 1, 2, 0], position: 1 };
        let next = remove_current_from_queue(&mut q, 1, &mut play_next, true, &mut shuffle);
        assert_eq!(next, Some(1)); // "C" shifted from 2 -> 1
        assert_eq!(q, vec!["A", "C", "D"]);
        assert!(shuffle.order.is_empty());
    }
}
