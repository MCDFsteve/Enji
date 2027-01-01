//! The engine of Enji Music. Commands hand jobs to the worker thread, which
//! talks to NetEase and plays the songs; the engine copies the worker's
//! state each time the worker wakes it.

#[cfg(any(target_os = "android", test))]
#[cfg_attr(test, allow(dead_code))]
mod android_audio;
mod audio;
mod beats;
mod covers;
mod downloads;
#[cfg(target_os = "ios")]
mod ios_audio;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod k20;
mod keys;
mod listens;
mod local;
mod lyrics;
mod net;
mod playlists;
mod plugins;
mod resume;
mod shuffle;
mod song_cache;
mod state_sync;
mod store;
mod together;
#[cfg(target_os = "tvos")]
mod tv_audio;
mod update;
#[cfg(any(target_os = "android", test))]
#[cfg_attr(test, allow(dead_code))]
mod usb_audio;
#[cfg(target_os = "watchos")]
mod watch_audio;

use bern::{CommandError, media::MediaSource, prelude::Answer};
use enji_kit::{convert, plays, search::FilterQuery};
use enji_protocol::enji::{
    self, Album, Appearance, CloseAction, CopyKind, CustomFont, DesktopLyricEffect, FilteredArtist,
    FilteredChooser, FilteredFonts, FilteredHistory, FilteredLibrary, FilteredMiniQueue,
    FilteredPlugins, FilteredSongs, FilteredUser, Folder, FontOption, GlobalKeyAction, KeyAction,
    Login, LyricAlign, LyricSize, MiniQueueRow, MiniWindowTheme, Offer, Panel, Played, Playlist,
    Plugin, Quality, RuntimeLogEntry, RuntimeLogLevel, RuntimeLogSnapshot, Song, SongOrder, Source,
    State, TopRange,
};
use net::Job;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::mpsc;

pub struct EnjiEngine {
    state: State,
    shared: Arc<Mutex<state_sync::SharedState>>,
    /// The worker changed `shared`: `wake` wakes for other parts too, many
    /// times a second, and this state is too big to copy each time.
    changed: Arc<AtomicBool>,
    /// Exact protocol field indices that changed since the last publish;
    /// drained by `enji::Engine::take_dirty_fields`.
    pending_dirty: Vec<usize>,
    /// The last `wake` found nothing changed.
    quiet: bool,
    jobs: Option<mpsc::UnboundedSender<Job>>,
    /// Set on Android after requesting All Files Access so `wake()` starts the
    /// whole-storage scan automatically once permission is granted.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pending_auto_scan: Option<std::time::Instant>,
    /// Keeps the throttled runtime log waker subscription alive for this engine.
    log_subscription: Option<bern::logs::LogSubscription>,
    /// Last observed `bern::logs::latest_seq()` for exact dirty tracking.
    last_log_seq: u64,
    /// Whether initial OS global shortcuts have been registered with this engine's waker.
    global_shortcuts_synced: bool,
}

impl Default for EnjiEngine {
    fn default() -> Self {
        let _ = bern::logs::install_log_bridge();
        let state = net::initial_state();
        let last_log_seq = bern::logs::latest_seq();
        enji_kit::set_core_flags(enji_kit::CoreFlags {
            netease: state.netease,
            hot_search: state.hot_search,
            signed_in: state.login == Login::In,
        });
        Self {
            shared: Arc::new(Mutex::new(state_sync::SharedState::new(state.clone()))),
            changed: Arc::new(AtomicBool::new(true)),
            pending_dirty: Vec::new(),
            quiet: false,
            state,
            jobs: None,
            pending_auto_scan: None,
            log_subscription: None,
            last_log_seq,
            global_shortcuts_synced: false,
        }
    }
}

impl Drop for EnjiEngine {
    fn drop(&mut self) {
        // Closing the job channel lets `net::run` break and flush; flush here as well
        // in case `EnjiEngine` drops before the worker thread finishes exiting.
        self.jobs.take();
        bern::global_shortcut::clear();
        enji_kit::store::flush();
    }
}

impl EnjiEngine {
    fn start(&mut self) {
        if self.jobs.is_some() {
            return;
        }
        let (jobs, receive) = mpsc::unbounded_channel();
        let (shared, changed, waker, own) = (
            self.shared.clone(),
            self.changed.clone(),
            bern::wake::waker(),
            jobs.clone(),
        );
        let started = std::thread::Builder::new()
            .name("enji-worker".into())
            .spawn(move || {
                enji_kit::runtime().block_on(net::run(receive, own, shared, changed, waker))
            });
        if started.is_ok() {
            self.jobs = Some(jobs);
        }
    }

    fn sync_live(&mut self) {
        use enji::field_index as F;
        enji_kit::live::read(|live| {
            if self.state.progress.to_bits() != live.progress.to_bits() {
                self.state.progress = live.progress;
                self.pending_dirty.push(F::PROGRESS);
            }
            if self.state.elapsed != live.elapsed {
                self.state.elapsed.clone_from(&live.elapsed);
                self.pending_dirty.push(F::ELAPSED);
            }
            if self.state.lyric_lit.to_bits() != live.lit.to_bits() {
                self.state.lyric_lit = live.lit;
                self.pending_dirty.push(F::LYRIC_LIT);
            }
            if self.state.lyric_clock.to_bits() != live.clock.to_bits() {
                self.state.lyric_clock = live.clock;
                self.pending_dirty.push(F::LYRIC_CLOCK);
            }
            if self.state.lyric_since.to_bits() != live.since.to_bits() {
                self.state.lyric_since = live.since;
                self.pending_dirty.push(F::LYRIC_SINCE);
            }
            if self.state.cover_pulse_soft != live.pulse_soft {
                self.state.cover_pulse_soft = live.pulse_soft;
                self.pending_dirty.push(F::COVER_PULSE_SOFT);
            }
            if self.state.cover_pulse != live.pulse {
                self.state.cover_pulse = live.pulse;
                self.pending_dirty.push(F::COVER_PULSE);
            }
            if self.state.cover_pulse_strong != live.pulse_strong {
                self.state.cover_pulse_strong = live.pulse_strong;
                self.pending_dirty.push(F::COVER_PULSE_STRONG);
            }
        });
    }

    fn sync_logs(&mut self) {
        use enji::field_index as F;
        let latest_seq = bern::logs::latest_seq();
        if latest_seq != self.last_log_seq {
            self.last_log_seq = latest_seq;
            self.state.runtime_log_revision = self.state.runtime_log_revision.wrapping_add(1);
            self.pending_dirty.push(F::RUNTIME_LOG_REVISION);
        }
        let active_level = from_bern_log_level(bern::logs::level());
        if self.state.runtime_log_level != active_level {
            self.state.runtime_log_level = active_level;
            self.pending_dirty.push(F::RUNTIME_LOG_LEVEL);
        }
    }

    fn submit(&mut self, job: Job) -> Result<(), CommandError> {
        self.start();
        self.jobs
            .as_ref()
            .ok_or_else(|| CommandError::new("unavailable", "the worker did not start"))?
            .send(job)
            .map_err(|e| CommandError::new("unavailable", e.to_string()))
    }
}

impl enji::Engine for EnjiEngine {
    fn state(&self) -> &State {
        &self.state
    }

    fn wake(&mut self) {
        self.start();
        if self.log_subscription.is_none()
            && let Some(waker) = bern::wake::waker()
        {
            self.log_subscription = Some(bern::logs::subscribe_waker(waker));
        }
        if !self.global_shortcuts_synced && bern::wake::waker().is_some() {
            self.global_shortcuts_synced = true;
            keys::queue_os_global_shortcuts(&self.state);
        }
        for id in bern::global_shortcut::take_triggered() {
            if let Some(action) = keys::action_from_global_id(&id) {
                let _ = self.submit(Job::TriggerGlobalShortcut(action));
            }
        }
        #[cfg(target_os = "android")]
        if let Some(asked_at) = self.pending_auto_scan {
            if bern::platform::all_files_allowed() {
                self.pending_auto_scan = None;
                let _ = self.submit(Job::AutoScanLocal);
            } else if asked_at.elapsed() >= std::time::Duration::from_secs(600) {
                self.pending_auto_scan = None;
            }
        }
        if !self.changed.swap(false, Ordering::Acquire) {
            self.sync_live();
            self.sync_logs();
            self.quiet = self.pending_dirty.is_empty();
            return;
        }
        let (signed_in, account_key, netease, hot_search) = (
            self.state.login == Login::In,
            self.state.account_scroll_key.clone(),
            self.state.netease,
            self.state.hot_search,
        );
        let synced = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sync_into(&mut self.state, &mut self.pending_dirty);
        self.sync_live();
        self.sync_logs();
        self.quiet = self.pending_dirty.is_empty();
        if !synced {
            return;
        }
        // The modules follow the account and the NetEase switch.
        let now_signed_in = self.state.login == Login::In;
        enji_kit::set_core_flags(enji_kit::CoreFlags {
            netease: self.state.netease,
            hot_search: self.state.hot_search,
            signed_in: now_signed_in,
        });
        let switched = now_signed_in
            && !self.state.account_scroll_key.is_empty()
            && self.state.account_scroll_key != account_key;
        if now_signed_in != signed_in || switched {
            enji::emit::account_changed(now_signed_in);
        }
        if self.state.netease != netease {
            enji::emit::netease_changed(self.state.netease);
        }
        if self.state.hot_search != hot_search {
            enji::emit::hot_search_changed(self.state.hot_search);
        }
    }

    fn take_dirty_fields(&mut self) -> Option<Vec<usize>> {
        Some(std::mem::take(&mut self.pending_dirty))
    }

    fn quiet(&self) -> bool {
        self.quiet
    }
}

impl enji::Commands for EnjiEngine {
    fn refresh(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Refresh)
    }
    fn sign_in(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SignIn)
    }
    fn cancel_sign_in(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelSignIn)
    }
    fn save_sign_in_code(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SaveCode)
    }
    fn sign_out(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SignOut)
    }
    fn add_account(&mut self) -> Result<(), CommandError> {
        self.submit(Job::AddAccount)
    }
    fn switch_account(&mut self, uid: i64) -> Result<(), CommandError> {
        self.submit(Job::SwitchAccount(uid))
    }
    fn remove_account(&mut self, uid: i64) -> Result<(), CommandError> {
        self.submit(Job::RemoveAccount(uid))
    }
    fn begin_edit_profile(&mut self) -> Result<(), CommandError> {
        self.submit(Job::BeginEditProfile)
    }
    fn cancel_edit_profile(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelEditProfile)
    }
    fn update_profile(
        &mut self,
        nickname: String,
        signature: String,
        gender: i64,
    ) -> Result<(), CommandError> {
        self.submit(Job::UpdateProfile {
            nickname,
            signature,
            gender,
        })
    }
    fn upload_avatar(&mut self, file: MediaSource) -> Result<(), CommandError> {
        self.submit(Job::UploadAvatar(file.url))
    }
    fn begin_edit_playlist(&mut self) -> Result<(), CommandError> {
        self.submit(Job::BeginEditPlaylist)
    }
    fn cancel_edit_playlist(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelEditPlaylist)
    }
    fn update_playlist_info(
        &mut self,
        name: String,
        description: String,
    ) -> Result<(), CommandError> {
        let id = self.state.opened.as_ref().map_or(0, |list| list.id);
        self.submit(Job::UpdatePlaylistInfo {
            id,
            name,
            description,
        })
    }
    fn upload_playlist_cover(&mut self, file: MediaSource) -> Result<(), CommandError> {
        self.submit(Job::UploadPlaylistCover(file.url))
    }
    fn open_playlist(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::Open(id))
    }
    fn show_playlist(&mut self, list: Playlist) -> Result<(), CommandError> {
        self.submit(Job::Show(list))
    }
    fn close_playlist(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Close)
    }
    fn locate_current_in_playlist(&mut self) -> Result<(), CommandError> {
        self.submit(Job::LocateCurrentInPlaylist)
    }
    fn add_folder(&mut self, folder: MediaSource) -> Result<(), CommandError> {
        match bern::files::list(&folder.url) {
            Ok(_) => self.submit(Job::AddFolder(folder.url)),
            Err(_) => self.submit(Job::RefuseFolder),
        }
    }
    fn remove_folder(&mut self, key: i64) -> Result<(), CommandError> {
        self.submit(Job::RemoveFolder(place(key)?))
    }
    fn auto_scan_local(&mut self) -> Result<(), CommandError> {
        #[cfg(target_os = "android")]
        if !bern::platform::all_files_allowed() {
            self.pending_auto_scan = Some(std::time::Instant::now());
            if let Err(err) = bern::platform::ask_all_files() {
                self.pending_auto_scan = None;
                let _ = self.submit(Job::Fail(format!("无法打开存储权限设置：{}", err.message)));
            }
            return Ok(());
        }
        self.pending_auto_scan = None;
        self.submit(Job::AutoScanLocal)
    }
    fn rescan(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Rescan)
    }
    fn begin_matching(&mut self, source: Source, index: i64) -> Result<(), CommandError> {
        self.submit(Job::BeginMatching(source, place(index)?))
    }
    fn cancel_matching(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelMatching)
    }
    fn search_matching(&mut self, text: String) -> Result<(), CommandError> {
        self.submit(Job::SearchMatching(text))
    }
    fn choose_match(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::ChooseMatch(id))
    }
    fn unmatch(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Unmatch)
    }
    fn play_next(&mut self, source: Source, index: i64) -> Result<(), CommandError> {
        self.submit(Job::PlayNext(source, place(index)?))
    }
    fn add_to_queue(&mut self, source: Source, index: i64) -> Result<(), CommandError> {
        self.submit(Job::AddToQueue(source, place(index)?))
    }
    fn remove_from_queue(&mut self, index: i64) -> Result<(), CommandError> {
        self.submit(Job::RemoveFromQueue(place(index)?))
    }
    fn clear_play_next(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ClearPlayNext)
    }
    fn remove_history(&mut self, key: i64) -> Result<(), CommandError> {
        self.submit(Job::RemoveHistory(place(key)?))
    }
    fn clear_history(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ClearHistory)
    }
    fn choose_playlist(&mut self, source: Source, index: i64) -> Result<(), CommandError> {
        self.submit(Job::ChoosePlaylist(source, place(index)?))
    }
    fn choose_current_playlist(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ChooseCurrentPlaylist)
    }
    fn cancel_choosing(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelChoosing)
    }
    fn add_to_playlist(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::AddToPlaylist(id))
    }
    fn remove_from_playlist(&mut self, index: i64) -> Result<(), CommandError> {
        self.submit(Job::RemoveFromPlaylist(place(index)?))
    }
    fn begin_naming(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Naming(true))
    }
    fn begin_naming_local(&mut self) -> Result<(), CommandError> {
        self.submit(Job::BeginNamingLocal)
    }
    fn set_naming_local(&mut self, local: bool) -> Result<(), CommandError> {
        self.submit(Job::SetNamingLocal(local))
    }
    fn cancel_naming(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Naming(false))
    }
    fn create_playlist(&mut self, name: String) -> Result<(), CommandError> {
        if name.trim().is_empty() {
            return Err(CommandError::new("empty_name", "a playlist needs a name"));
        }
        self.submit(Job::CreatePlaylist(name.trim().to_string()))
    }
    fn ask_delete_playlist(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::AskDelete(id))
    }
    fn confirm_delete(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ConfirmDelete)
    }
    fn cancel_delete(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelDelete)
    }
    fn ask_delete_download(&mut self, url: String, title: String) -> Result<(), CommandError> {
        self.submit(Job::AskDeleteDownload { url, title })
    }
    fn confirm_delete_download(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ConfirmDeleteDownload)
    }
    fn cancel_delete_download(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelDeleteDownload)
    }
    fn play_playlist(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::PlayPlaylist(id))
    }
    fn set_netease(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetNetease(on))
    }
    fn set_online_info(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetOnlineInfo(on))
    }
    fn play(&mut self, source: Source, index: i64) -> Result<(), CommandError> {
        if index < 0 {
            return Err(CommandError::new("invalid_index", "the index starts at 0"));
        }
        self.submit(Job::Play(source, index as usize))
    }
    fn toggle(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Toggle)
    }
    fn next_song(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Next)
    }
    fn previous_song(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Previous)
    }
    fn seek(&mut self, progress: f64) -> Result<(), CommandError> {
        self.submit(Job::Seek(progress))
    }
    fn seek_line(&mut self, key: i64) -> Result<(), CommandError> {
        self.submit(Job::SeekLine(key))
    }
    fn set_volume(&mut self, volume: f64) -> Result<(), CommandError> {
        self.submit(Job::Volume(volume))
    }
    fn step_volume(&mut self, up: bool) -> Result<(), CommandError> {
        self.submit(Job::StepVolume(up))
    }
    fn enter_mini_window(&mut self) -> Result<(), CommandError> {
        self.submit(Job::EnterMiniWindow)
    }
    fn set_mini_window(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetMiniWindow(shown))
    }
    fn toggle_mini_window(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ToggleMiniWindow)
    }
    fn restore_from_mini(&mut self) -> Result<(), CommandError> {
        self.submit(Job::RestoreFromMini)
    }
    fn close_mini_window(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CloseMiniWindow)
    }
    fn toggle_mini_volume(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ToggleMiniVolume)
    }
    fn toggle_mini_playlist(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ToggleMiniPlaylist)
    }
    fn set_mini_window_blur(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetMiniWindowBlur(on))
    }
    fn set_mini_window_snap(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetMiniWindowSnap(on))
    }
    fn set_mini_window_theme(&mut self, theme: MiniWindowTheme) -> Result<(), CommandError> {
        self.submit(Job::SetMiniWindowTheme(theme))
    }
    fn set_mini_window_lyric_effect(
        &mut self,
        effect: DesktopLyricEffect,
    ) -> Result<(), CommandError> {
        self.submit(Job::SetMiniWindowLyricEffect(effect))
    }
    fn set_ui_font(&mut self, family: String) -> Result<(), CommandError> {
        self.submit(Job::SetUiFont(family))
    }
    fn set_lyric_font(&mut self, family: String) -> Result<(), CommandError> {
        self.submit(Job::SetLyricFont(family))
    }
    fn set_track_font(&mut self, family: String) -> Result<(), CommandError> {
        self.submit(Job::SetTrackFont(family))
    }
    fn import_font(&mut self, file: MediaSource) -> Result<(), CommandError> {
        self.submit(Job::ImportFont(file.url))
    }
    fn remove_custom_font(&mut self, file: String) -> Result<(), CommandError> {
        self.submit(Job::RemoveCustomFont(file))
    }
    fn set_loudness_enabled(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetLoudnessEnabled(on))
    }
    fn set_loudness_provider(&mut self, id: String) -> Result<(), CommandError> {
        self.submit(Job::SetLoudnessProvider(id))
    }
    fn toggle_mute(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ToggleMute)
    }
    fn browse_lyrics(&mut self, active: bool) -> Result<(), CommandError> {
        self.submit(Job::Browse(active))
    }
    fn play_queued(&mut self, index: i64) -> Result<(), CommandError> {
        if index < 0 {
            return Err(CommandError::new("invalid_index", "the index starts at 0"));
        }
        self.submit(Job::PlayQueued(index as usize))
    }
    fn next_mode(&mut self) -> Result<(), CommandError> {
        self.submit(Job::NextMode)
    }
    fn show_panel(&mut self, panel: Panel) -> Result<(), CommandError> {
        self.submit(Job::ShowPanel(panel))
    }
    fn toggle_panel(&mut self, panel: Panel) -> Result<(), CommandError> {
        self.submit(Job::TogglePanel(panel))
    }
    fn set_comments_enabled(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetCommentsEnabled(on))
    }
    fn set_details_enabled(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetDetailsEnabled(on))
    }
    fn more_comments(&mut self) -> Result<(), CommandError> {
        self.submit(Job::MoreComments)
    }
    fn set_quality(&mut self, quality: Quality) -> Result<(), CommandError> {
        self.submit(Job::SetQuality(quality))
    }
    fn set_order(&mut self, order: SongOrder) -> Result<(), CommandError> {
        self.submit(Job::SetOrder(order))
    }
    fn set_order_reversed(&mut self, reversed: bool) -> Result<(), CommandError> {
        self.submit(Job::SetOrderReversed(reversed))
    }
    fn set_show_plays(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetShowPlays(shown))
    }
    fn set_report_listening(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetReportListening(on))
    }
    fn set_usb_exclusive(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetUsbExclusive(on))
    }
    fn play_fm(&mut self) -> Result<(), CommandError> {
        self.submit(Job::PlayFm)
    }
    fn fm_dislike(&mut self) -> Result<(), CommandError> {
        self.submit(Job::FmDislike)
    }
    fn dislike_current(&mut self) -> Result<(), CommandError> {
        self.submit(Job::DislikeCurrent)
    }
    fn set_fm_on_start(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetFmOnStart(on))
    }
    fn set_together(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetTogether(on))
    }
    fn open_together(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SetTogetherOpen(true))
    }
    fn close_together(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SetTogetherOpen(false))
    }
    fn create_together(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CreateTogether)
    }
    fn join_together(&mut self, link: String) -> Result<(), CommandError> {
        self.submit(Job::JoinTogether(link))
    }
    fn leave_together(&mut self) -> Result<(), CommandError> {
        self.submit(Job::LeaveTogether)
    }
    fn copy_together_link(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CopyTogetherLink)
    }
    fn set_heart_mode(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetHeartMode(on))
    }
    fn set_default_playlist(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::SetDefaultPlaylist(id))
    }
    fn page_changed(&mut self, library: bool) -> Result<(), CommandError> {
        self.submit(Job::PageChanged(library))
    }
    fn set_show_translation(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetTranslation(shown))
    }
    fn set_show_furigana(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetFurigana(shown))
    }
    fn set_lyric_size(&mut self, size: LyricSize) -> Result<(), CommandError> {
        self.submit(Job::SetLyricSize(size))
    }
    fn step_lyric_size(&mut self, larger: bool) -> Result<(), CommandError> {
        self.submit(Job::StepLyricSize(larger))
    }
    fn set_lyric_align(&mut self, align: LyricAlign) -> Result<(), CommandError> {
        self.submit(Job::SetLyricAlign(align))
    }
    fn set_backdrop(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetBackdrop(shown))
    }
    fn set_cover_glow(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetCoverGlow(shown))
    }
    fn set_low_power(&mut self, enabled: bool) -> Result<(), CommandError> {
        self.submit(Job::SetLowPower(enabled))
    }
    fn set_show_format(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetShowFormat(shown))
    }
    fn download(&mut self, source: Source, index: i64) -> Result<(), CommandError> {
        self.submit(Job::Download(source, place(index)?))
    }
    fn download_current(&mut self) -> Result<(), CommandError> {
        self.submit(Job::DownloadCurrent)
    }
    fn set_plugin_enabled(&mut self, id: String, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetPluginEnabled(id, on))
    }
    fn set_plugin_bool(
        &mut self,
        plugin: String,
        id: String,
        value: bool,
    ) -> Result<(), CommandError> {
        self.submit(Job::SetPluginBool(plugin, id, value))
    }
    fn set_plugin_number_position(
        &mut self,
        plugin: String,
        id: String,
        position: f64,
    ) -> Result<(), CommandError> {
        if !position.is_finite() || !(0.0..=1.0).contains(&position) {
            return Err(CommandError::new(
                "invalid_position",
                "the slider position must be between 0 and 1",
            ));
        }
        self.submit(Job::SetPluginNumberPosition(plugin, id, position))
    }
    fn set_plugin_choice(
        &mut self,
        plugin: String,
        id: String,
        value: String,
    ) -> Result<(), CommandError> {
        self.submit(Job::SetPluginChoice(plugin, id, value))
    }
    fn open_plugin_actions(&mut self, song: Song, player: bool) -> Result<(), CommandError> {
        self.submit(Job::OpenPluginActions(song, player))
    }
    fn close_plugin_actions(&mut self, token: i64) -> Result<(), CommandError> {
        self.submit(Job::ClosePluginActions(token))
    }
    fn run_plugin_action(
        &mut self,
        plugin: String,
        id: String,
        token: i64,
    ) -> Result<(), CommandError> {
        self.submit(Job::RunPluginAction(plugin, id, token))
    }
    fn remove_plugin(&mut self, id: String) -> Result<(), CommandError> {
        self.submit(Job::RemovePlugin(id))
    }
    fn open_account(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenAccount)
    }
    fn set_top_range(&mut self, range: TopRange) -> Result<(), CommandError> {
        self.submit(Job::SetTopRange(range))
    }
    fn set_on_close(&mut self, action: CloseAction) -> Result<(), CommandError> {
        self.submit(Job::SetOnClose(action))
    }
    fn set_annual_report(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetAnnualReport(on))
    }
    fn open_report(&mut self, year: i64) -> Result<(), CommandError> {
        self.submit(Job::OpenReport(year))
    }
    fn close_report(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CloseReport)
    }
    fn open_plugins(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SetPluginsOpen(true))
    }
    fn close_plugins(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SetPluginsOpen(false))
    }
    fn load_offers(&mut self) -> Result<(), CommandError> {
        self.submit(Job::LoadOffers)
    }
    fn install_plugin(&mut self, id: String) -> Result<(), CommandError> {
        self.submit(Job::InstallPlugin(id))
    }
    fn import_plugin(&mut self, file: MediaSource) -> Result<(), CommandError> {
        self.submit(Job::ImportPlugin(file.url))
    }
    fn set_word_lyrics(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetWordLyrics(on))
    }

    fn set_hot_search(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetHotSearch(on))
    }
    fn set_cover_lyrics(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetCoverLyrics(shown))
    }
    fn set_desktop_lyrics(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetDesktopLyrics(shown))
    }
    fn set_desktop_lyrics_locked(&mut self, locked: bool) -> Result<(), CommandError> {
        self.submit(Job::SetDesktopLyricsLocked(locked))
    }
    fn set_desktop_lyric_value(
        &mut self,
        field: enji::DesktopLyricValue,
        value: f64,
    ) -> Result<(), CommandError> {
        if !value.is_finite() {
            return Err(CommandError::new(
                "invalid_value",
                "expected a finite number",
            ));
        }
        self.submit(Job::EditDesktopStyle(net::DesktopEdit::Number(
            field, value,
        )))
    }
    fn set_desktop_lyric_color(&mut self, primary: bool, rgb: i64) -> Result<(), CommandError> {
        self.submit(Job::EditDesktopStyle(net::DesktopEdit::Color {
            primary,
            rgb,
        }))
    }
    fn set_desktop_lyric_effect(
        &mut self,
        effect: enji::DesktopLyricEffect,
    ) -> Result<(), CommandError> {
        self.submit(Job::EditDesktopStyle(net::DesktopEdit::Effect(effect)))
    }
    fn set_bern_credit(&mut self, on: bool) -> Result<(), CommandError> {
        self.submit(Job::SetBernCredit(on))
    }
    fn open_bern_homepage(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenBernHomepage)
    }
    fn set_auto_check_updates(&mut self, enabled: bool) -> Result<(), CommandError> {
        self.submit(Job::SetAutoCheckUpdates(enabled))
    }
    fn check_update(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CheckUpdate)
    }
    fn open_update_modal(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenUpdateModal)
    }
    fn dismiss_update_modal(&mut self) -> Result<(), CommandError> {
        self.submit(Job::DismissUpdateModal)
    }
    fn start_update_download(&mut self) -> Result<(), CommandError> {
        self.submit(Job::StartUpdateDownload)
    }
    fn cancel_update_download(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CancelUpdateDownload)
    }
    fn apply_downloaded_update(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ApplyDownloadedUpdate)
    }
    fn open_update_release(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenUpdateRelease)
    }
    fn open_github_repo(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenGithubRepo)
    }
    fn copy_external_ai_prompt(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CopyExternalAiPrompt)
    }
    fn set_speaker_lyrics(&mut self, shown: bool) -> Result<(), CommandError> {
        self.submit(Job::SetSpeakerLyrics(shown))
    }
    fn set_appearance(&mut self, appearance: Appearance) -> Result<(), CommandError> {
        self.submit(Job::SetAppearance(appearance))
    }
    fn set_real_ip_enabled(&mut self, enabled: bool) -> Result<(), CommandError> {
        self.submit(Job::SetRealIpEnabled(enabled))
    }
    fn set_real_ip(&mut self, ip: String) -> Result<(), CommandError> {
        self.submit(Job::SetRealIp(ip))
    }
    fn set_web_ui_enabled(&mut self, enabled: bool) -> Result<(), CommandError> {
        self.submit(Job::SetWebUiEnabled(enabled))
    }
    fn set_web_ui_port(&mut self, port: String) -> Result<(), CommandError> {
        self.submit(Job::SetWebUiPort(port))
    }
    fn open_web_ui(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenWebUi)
    }
    fn copy_web_ui_url(&mut self, url: String) -> Result<(), CommandError> {
        self.submit(Job::CopyWebUiUrl(url))
    }
    fn copy_text(&mut self, kind: CopyKind, text: String) -> Result<(), CommandError> {
        self.submit(Job::CopyText(kind, text))
    }
    fn toggle_like(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ToggleLike)
    }
    fn shuffle(&mut self, source: Source) -> Result<(), CommandError> {
        self.submit(Job::Shuffle(source))
    }
    fn play_filtered(
        &mut self,
        source: Source,
        keyword: String,
        shuffle: bool,
    ) -> Result<(), CommandError> {
        self.submit(Job::PlayFiltered(source, keyword, shuffle))
    }
    fn open_album(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::OpenAlbum(id))
    }
    fn open_artist(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::OpenArtist(id))
    }
    fn toggle_album_subscribe(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ToggleAlbumSubscribe)
    }
    fn open_album_comments(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenAlbumComments)
    }
    fn close_album_comments(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CloseAlbumComments)
    }
    fn more_album_comments(&mut self) -> Result<(), CommandError> {
        self.submit(Job::MoreAlbumComments)
    }
    fn open_current_artists(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenCurrentArtists)
    }
    fn open_detail_artists(&mut self) -> Result<(), CommandError> {
        self.submit(Job::OpenDetailArtists)
    }
    fn pick_artist(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::PickArtist(id))
    }
    fn close_artist_picker(&mut self) -> Result<(), CommandError> {
        self.submit(Job::CloseArtistPicker)
    }
    fn open_user(&mut self, id: i64) -> Result<(), CommandError> {
        self.submit(Job::OpenUser(id))
    }
    fn back(&mut self) -> Result<(), CommandError> {
        self.submit(Job::Back)
    }
    fn set_detail_overlay(&mut self, active: bool) -> Result<(), CommandError> {
        self.submit(Job::SetDetailOverlay(active))
    }
    fn dismiss_error(&mut self) -> Result<(), CommandError> {
        self.submit(Job::DismissError)
    }
    fn set_songs(&mut self, source: Source, songs: Vec<Song>) -> Result<(), CommandError> {
        self.submit(Job::SetSongs(source, songs))
    }
    fn show_error(&mut self, message: String) -> Result<(), CommandError> {
        self.submit(Job::Fail(message))
    }
    fn set_sleep_timer(&mut self, minutes: i64) -> Result<(), CommandError> {
        self.submit(Job::SetSleepTimer(minutes))
    }
    fn set_sleep_timer_custom(&mut self, text: String) -> Result<(), CommandError> {
        self.submit(Job::SetSleepTimerCustom(text))
    }
    fn set_sleep_timer_end_of_track(&mut self) -> Result<(), CommandError> {
        self.submit(Job::SetSleepTimerEndOfTrack)
    }
    fn clear_sleep_timer(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ClearSleepTimer)
    }
    fn ensure_fonts(&mut self) -> Result<(), CommandError> {
        self.submit(Job::EnsureFonts)
    }
    fn ensure_local(&mut self, scan: bool) -> Result<(), CommandError> {
        self.submit(Job::EnsureLocal(scan))
    }
    fn ensure_history(&mut self) -> Result<(), CommandError> {
        self.submit(Job::EnsureHistory)
    }
    fn ensure_lyrics(&mut self) -> Result<(), CommandError> {
        self.submit(Job::EnsureLyrics)
    }
    fn ensure_queue_covers(&mut self) -> Result<(), CommandError> {
        self.submit(Job::EnsureQueueCovers)
    }
    fn ensure_online(&mut self) -> Result<(), CommandError> {
        self.submit(Job::EnsureOnline)
    }
    fn ensure_playlists(&mut self) -> Result<(), CommandError> {
        self.submit(Job::EnsurePlaylists)
    }
    fn set_runtime_log_level(&mut self, level: RuntimeLogLevel) -> Result<(), CommandError> {
        bern::logs::set_level(to_bern_log_level(&level));
        if self.state.runtime_log_level != level {
            self.state.runtime_log_level = level;
            self.pending_dirty
                .push(enji::field_index::RUNTIME_LOG_LEVEL);
        }
        Ok(())
    }
    fn clear_runtime_logs(&mut self) -> Result<(), CommandError> {
        bern::logs::clear();
        self.last_log_seq = bern::logs::latest_seq();
        self.state.runtime_log_revision = self.state.runtime_log_revision.wrapping_add(1);
        self.pending_dirty
            .push(enji::field_index::RUNTIME_LOG_REVISION);
        Ok(())
    }
    fn copy_runtime_logs(
        &mut self,
        level: RuntimeLogLevel,
        keyword: String,
        limit: i64,
    ) -> Result<(), CommandError> {
        self.submit(Job::CopyRuntimeLogs {
            level,
            keyword,
            limit,
        })
    }
    fn copy_runtime_log_line(&mut self, line: String) -> Result<(), CommandError> {
        self.submit(Job::CopyRuntimeLogLine(line))
    }
    fn export_runtime_logs(
        &mut self,
        target: String,
        level: RuntimeLogLevel,
        keyword: String,
        limit: i64,
    ) -> Result<(), CommandError> {
        self.submit(Job::ExportRuntimeLogs {
            target,
            level,
            keyword,
            limit,
        })
    }
    fn set_shortcut(&mut self, action: KeyAction, keys: String) -> Result<(), CommandError> {
        let normalized = keys::normalize(&keys)?;
        self.submit(Job::SetShortcut(action, normalized))
    }
    fn reset_shortcut(&mut self, action: KeyAction) -> Result<(), CommandError> {
        self.submit(Job::ResetShortcut(action))
    }
    fn reset_shortcuts(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ResetShortcuts)
    }
    fn set_global_shortcuts_enabled(&mut self, enabled: bool) -> Result<(), CommandError> {
        self.submit(Job::SetGlobalShortcutsEnabled(enabled))
    }
    fn set_global_shortcut(
        &mut self,
        action: GlobalKeyAction,
        keys: String,
    ) -> Result<(), CommandError> {
        let normalized = keys::normalize(&keys)?;
        self.submit(Job::SetGlobalShortcut(action, normalized))
    }
    fn reset_global_shortcut(&mut self, action: GlobalKeyAction) -> Result<(), CommandError> {
        self.submit(Job::ResetGlobalShortcut(action))
    }
    fn reset_global_shortcuts(&mut self) -> Result<(), CommandError> {
        self.submit(Job::ResetGlobalShortcuts)
    }
}

impl enji::Queries for EnjiEngine {
    fn runtime_logs(
        &self,
        level: RuntimeLogLevel,
        keyword: String,
        limit: i64,
        answer: Answer<RuntimeLogSnapshot>,
    ) {
        answer.ok(build_runtime_log_snapshot(level, &keyword, limit));
    }

    fn filter_playlist(&self, keyword: String, answer: Answer<FilteredSongs>) {
        answer.ok(build_filtered_songs(&self.state.opened_songs, &keyword));
    }

    fn filter_local(&self, keyword: String, answer: Answer<FilteredSongs>) {
        answer.ok(build_filtered_local(
            &self.state.local,
            &self.state.folders,
            &keyword,
        ));
    }

    fn filter_history(&self, keyword: String, answer: Answer<FilteredHistory>) {
        answer.ok(build_filtered_history(&self.state.history, &keyword));
    }

    fn filter_queue(&self, keyword: String, answer: Answer<FilteredSongs>) {
        answer.ok(build_filtered_songs(&self.state.queue, &keyword));
    }

    fn filter_mini_queue(&self, keyword: String, answer: Answer<FilteredMiniQueue>) {
        answer.ok(build_filtered_mini_queue(
            &self.state.mini_queue,
            &self.state.queue,
            &keyword,
        ));
    }

    fn filter_library(&self, keyword: String, answer: Answer<FilteredLibrary>) {
        answer.ok(build_filtered_library(&self.state, &keyword));
    }

    fn filter_playlist_chooser(&self, keyword: String, answer: Answer<FilteredChooser>) {
        answer.ok(build_filtered_chooser(&self.state, &keyword));
    }

    fn filter_artist(&self, keyword: String, answer: Answer<FilteredArtist>) {
        answer.ok(build_filtered_artist(
            &self.state.artist_songs,
            &self.state.artist_albums,
            &keyword,
        ));
    }

    fn filter_user(&self, keyword: String, answer: Answer<FilteredUser>) {
        answer.ok(build_filtered_user(
            &self.state.user_created_playlists,
            &self.state.user_subscribed_playlists,
            &self.state.user_top_songs,
            &keyword,
        ));
    }

    fn filter_fonts(&self, keyword: String, answer: Answer<FilteredFonts>) {
        answer.ok(build_filtered_fonts(
            &self.state.font_options,
            &self.state.custom_fonts,
            &keyword,
        ));
    }

    fn filter_plugins(&self, keyword: String, answer: Answer<FilteredPlugins>) {
        answer.ok(build_filtered_plugins(
            &self.state.plugins,
            &self.state.offers,
            &keyword,
        ));
    }
}

struct PreparedFolder<'a> {
    name: &'a str,
    path: Option<PathBuf>,
}

fn prepare_folders(folders: &[Folder]) -> Vec<PreparedFolder<'_>> {
    folders
        .iter()
        .filter(|folder| !folder.name.is_empty())
        .map(|folder| PreparedFolder {
            name: folder.name.as_str(),
            path: (!folder.path.is_empty()).then(|| PathBuf::from(&folder.path)),
        })
        .collect()
}

fn collect_matching_folders<'a>(
    song_file: &str,
    folders: &[PreparedFolder<'a>],
    unpathed_count: usize,
    out: &mut Vec<&'a str>,
) {
    out.clear();
    if song_file.is_empty() || folders.is_empty() {
        return;
    }
    let decoded = bern::files::file_path(song_file);
    let song_path = decoded.as_deref().unwrap_or_else(|| Path::new(song_file));
    for folder in folders {
        if let Some(folder_path) = &folder.path
            && song_path.starts_with(folder_path)
        {
            out.push(folder.name);
        }
    }
    if !out.is_empty() || unpathed_count == 0 {
        return;
    }
    // Fallback for system-managed folders without a local filesystem path (e.g. Android SAF).
    for folder in folders {
        if folder.path.is_none()
            && (unpathed_count == 1
                || song_file
                    .split(['/', '\\', '?', '#'])
                    .any(|seg| seg == folder.name))
        {
            out.push(folder.name);
        }
    }
}

pub(crate) fn filter_local_songs(
    songs: &[Song],
    folders: &[Folder],
    fq: &FilterQuery,
) -> Vec<Song> {
    if fq.is_empty() {
        return songs.to_vec();
    }
    let prepared = prepare_folders(folders);
    let unpathed_count = prepared.iter().filter(|f| f.path.is_none()).count();
    let mut extra: Vec<&str> = Vec::new();
    songs
        .iter()
        .filter(|song| {
            collect_matching_folders(&song.file, &prepared, unpathed_count, &mut extra);
            fq.matches_song(song, &extra)
        })
        .cloned()
        .collect()
}

fn build_filtered_songs(songs: &[Song], keyword: &str) -> FilteredSongs {
    let fq = FilterQuery::parse(keyword);
    let total = songs.len() as i64;
    if fq.is_empty() {
        return FilteredSongs {
            songs: songs.to_vec(),
            matched: total,
            total,
        };
    }
    let matched_songs: Vec<Song> = songs
        .iter()
        .filter(|song| fq.matches_song(song, &[]))
        .cloned()
        .collect();
    let matched = matched_songs.len() as i64;
    FilteredSongs {
        songs: matched_songs,
        matched,
        total,
    }
}

fn build_filtered_local(songs: &[Song], folders: &[Folder], keyword: &str) -> FilteredSongs {
    let fq = FilterQuery::parse(keyword);
    let total = songs.len() as i64;
    let matched_songs = filter_local_songs(songs, folders, &fq);
    let matched = matched_songs.len() as i64;
    FilteredSongs {
        songs: matched_songs,
        matched,
        total,
    }
}

fn build_filtered_history(history: &[Played], keyword: &str) -> FilteredHistory {
    let fq = FilterQuery::parse(keyword);
    let total = history.len() as i64;
    if fq.is_empty() {
        return FilteredHistory {
            items: history.to_vec(),
            matched: total,
            total,
        };
    }
    let items: Vec<Played> = history
        .iter()
        .filter(|played| fq.matches_song(&played.song, &[]))
        .cloned()
        .collect();
    let matched = items.len() as i64;
    FilteredHistory {
        items,
        matched,
        total,
    }
}

fn build_filtered_mini_queue(
    mini_queue: &[MiniQueueRow],
    queue: &[Song],
    keyword: &str,
) -> FilteredMiniQueue {
    let fq = FilterQuery::parse(keyword);
    let total = mini_queue.len() as i64;
    if fq.is_empty() {
        return FilteredMiniQueue {
            rows: mini_queue.to_vec(),
            matched: total,
            total,
        };
    }
    let aligned = mini_queue.len() == queue.len()
        && mini_queue
            .iter()
            .zip(queue.iter())
            .all(|(row, song)| row.index == song.index);
    let by_index: HashMap<i64, &Song> = if aligned {
        HashMap::new()
    } else {
        queue.iter().map(|song| (song.index, song)).collect()
    };
    let rows: Vec<MiniQueueRow> = mini_queue
        .iter()
        .enumerate()
        .filter(|(pos, row)| {
            let song = if aligned {
                queue.get(*pos)
            } else {
                by_index.get(&row.index).copied()
            };
            if let Some(song) = song {
                fq.matches_song(song, &[])
            } else {
                fq.matches_fields(&[&row.name, &row.artists])
            }
        })
        .map(|(_, row)| row.clone())
        .collect();
    let matched = rows.len() as i64;
    FilteredMiniQueue {
        rows,
        matched,
        total,
    }
}

fn matches_playlist(fq: &FilterQuery, list: &Playlist) -> bool {
    fq.matches_fields(&[&list.name, &list.detail])
}

fn matches_album(fq: &FilterQuery, album: &Album) -> bool {
    fq.matches_fields(&[&album.name, &album.detail])
}

fn build_filtered_library(state: &State, keyword: &str) -> FilteredLibrary {
    let fq = FilterQuery::parse(keyword);
    let total = (state.liked_list.is_some() as i64)
        + (state.created.len() as i64)
        + (state.collected.len() as i64)
        + (state.collected_albums.len() as i64)
        + (state.local_liked_list.is_some() as i64)
        + (state.local_playlists.len() as i64);
    if fq.is_empty() {
        return FilteredLibrary {
            liked_list: state.liked_list.clone(),
            created: state.created.clone(),
            collected: state.collected.clone(),
            collected_albums: state.collected_albums.clone(),
            local_liked_list: state.local_liked_list.clone(),
            local_playlists: state.local_playlists.clone(),
            matched: total,
            total,
        };
    }
    let liked_list = state
        .liked_list
        .as_ref()
        .filter(|list| matches_playlist(&fq, list))
        .cloned();
    let created: Vec<Playlist> = state
        .created
        .iter()
        .filter(|list| matches_playlist(&fq, list))
        .cloned()
        .collect();
    let collected: Vec<Playlist> = state
        .collected
        .iter()
        .filter(|list| matches_playlist(&fq, list))
        .cloned()
        .collect();
    let collected_albums: Vec<Album> = state
        .collected_albums
        .iter()
        .filter(|album| matches_album(&fq, album))
        .cloned()
        .collect();
    let local_liked_list = state
        .local_liked_list
        .as_ref()
        .filter(|list| matches_playlist(&fq, list))
        .cloned();
    let local_playlists: Vec<Playlist> = state
        .local_playlists
        .iter()
        .filter(|list| matches_playlist(&fq, list))
        .cloned()
        .collect();
    let matched = (liked_list.is_some() as i64)
        + (created.len() as i64)
        + (collected.len() as i64)
        + (collected_albums.len() as i64)
        + (local_liked_list.is_some() as i64)
        + (local_playlists.len() as i64);
    FilteredLibrary {
        liked_list,
        created,
        collected,
        collected_albums,
        local_liked_list,
        local_playlists,
        matched,
        total,
    }
}

fn build_filtered_chooser(state: &State, keyword: &str) -> FilteredChooser {
    let fq = FilterQuery::parse(keyword);
    let owned_cloud_total = state.mine.iter().filter(|list| list.owned).count() as i64;
    let total = (state.local_liked_list.is_some() as i64)
        + (state.local_playlists.len() as i64)
        + owned_cloud_total;
    if fq.is_empty() {
        let owned_cloud: Vec<Playlist> = state
            .mine
            .iter()
            .filter(|list| list.owned)
            .cloned()
            .collect();
        return FilteredChooser {
            local_liked_list: state.local_liked_list.clone(),
            local_playlists: state.local_playlists.clone(),
            owned_cloud,
            matched: total,
            total,
        };
    }
    let local_liked_list = state
        .local_liked_list
        .as_ref()
        .filter(|list| matches_playlist(&fq, list))
        .cloned();
    let local_playlists: Vec<Playlist> = state
        .local_playlists
        .iter()
        .filter(|list| matches_playlist(&fq, list))
        .cloned()
        .collect();
    let owned_cloud: Vec<Playlist> = state
        .mine
        .iter()
        .filter(|list| list.owned && matches_playlist(&fq, list))
        .cloned()
        .collect();
    let matched = (local_liked_list.is_some() as i64)
        + (local_playlists.len() as i64)
        + (owned_cloud.len() as i64);
    FilteredChooser {
        local_liked_list,
        local_playlists,
        owned_cloud,
        matched,
        total,
    }
}

fn build_filtered_artist(
    artist_songs: &[Song],
    artist_albums: &[Album],
    keyword: &str,
) -> FilteredArtist {
    let fq = FilterQuery::parse(keyword);
    let total_songs = artist_songs.len() as i64;
    let total_albums = artist_albums.len() as i64;
    if fq.is_empty() {
        return FilteredArtist {
            songs: artist_songs.to_vec(),
            albums: artist_albums.to_vec(),
            matched_songs: total_songs,
            matched_albums: total_albums,
            total_songs,
            total_albums,
        };
    }
    let songs: Vec<Song> = artist_songs
        .iter()
        .filter(|song| fq.matches_song(song, &[]))
        .cloned()
        .collect();
    let albums: Vec<Album> = artist_albums
        .iter()
        .filter(|album| matches_album(&fq, album))
        .cloned()
        .collect();
    let matched_songs = songs.len() as i64;
    let matched_albums = albums.len() as i64;
    FilteredArtist {
        songs,
        albums,
        matched_songs,
        matched_albums,
        total_songs,
        total_albums,
    }
}

fn build_filtered_user(
    created: &[Playlist],
    subscribed: &[Playlist],
    top_songs: &[Song],
    keyword: &str,
) -> FilteredUser {
    let fq = FilterQuery::parse(keyword);
    let total = (created.len() + subscribed.len() + top_songs.len()) as i64;
    if fq.is_empty() {
        return FilteredUser {
            created_playlists: created.to_vec(),
            subscribed_playlists: subscribed.to_vec(),
            top_songs: top_songs.to_vec(),
            matched: total,
            total,
        };
    }
    let created_playlists: Vec<Playlist> = created
        .iter()
        .filter(|list| matches_playlist(&fq, list))
        .cloned()
        .collect();
    let subscribed_playlists: Vec<Playlist> = subscribed
        .iter()
        .filter(|list| matches_playlist(&fq, list))
        .cloned()
        .collect();
    let matched_top_songs: Vec<Song> = top_songs
        .iter()
        .filter(|song| fq.matches_song(song, &[]))
        .cloned()
        .collect();
    let matched =
        (created_playlists.len() + subscribed_playlists.len() + matched_top_songs.len()) as i64;
    FilteredUser {
        created_playlists,
        subscribed_playlists,
        top_songs: matched_top_songs,
        matched,
        total,
    }
}

fn matches_custom_font(fq: &FilterQuery, font: &CustomFont) -> bool {
    let mut fields: Vec<&str> = Vec::with_capacity(2 + font.families.len());
    fields.push(&font.family);
    fields.push(&font.file);
    for family in &font.families {
        fields.push(family.as_str());
    }
    fq.matches_fields(&fields)
}

fn build_filtered_fonts(
    options: &[FontOption],
    custom: &[CustomFont],
    keyword: &str,
) -> FilteredFonts {
    let fq = FilterQuery::parse(keyword);
    let total = (options.len() + custom.len()) as i64;
    if fq.is_empty() {
        return FilteredFonts {
            font_options: options.to_vec(),
            custom_fonts: custom.to_vec(),
            matched: total,
            total,
        };
    }
    let font_options: Vec<FontOption> = options
        .iter()
        .filter(|opt| fq.matches_fields(&[&opt.label, &opt.family]))
        .cloned()
        .collect();
    let custom_fonts: Vec<CustomFont> = custom
        .iter()
        .filter(|font| matches_custom_font(&fq, font))
        .cloned()
        .collect();
    let matched = (font_options.len() + custom_fonts.len()) as i64;
    FilteredFonts {
        font_options,
        custom_fonts,
        matched,
        total,
    }
}

fn build_filtered_plugins(
    plugins: &[Plugin],
    offers: &[Offer],
    keyword: &str,
) -> FilteredPlugins {
    let fq = FilterQuery::parse(keyword);
    let total = (plugins.len() + offers.len()) as i64;
    if fq.is_empty() {
        return FilteredPlugins {
            plugins: plugins.to_vec(),
            offers: offers.to_vec(),
            matched: total,
            total,
        };
    }
    let matched_plugins: Vec<Plugin> = plugins
        .iter()
        .filter(|p| {
            fq.matches_fields(&[&p.name, &p.id, &p.description, &p.author, &p.platforms])
        })
        .cloned()
        .collect();
    let matched_offers: Vec<Offer> = offers
        .iter()
        .filter(|o| {
            fq.matches_fields(&[&o.name, &o.id, &o.description, &o.author, &o.platforms])
        })
        .cloned()
        .collect();
    let matched = (matched_plugins.len() + matched_offers.len()) as i64;
    FilteredPlugins {
        plugins: matched_plugins,
        offers: matched_offers,
        matched,
        total,
    }
}

fn build_runtime_log_snapshot(
    level: RuntimeLogLevel,
    keyword: &str,
    limit: i64,
) -> RuntimeLogSnapshot {
    let filter = runtime_log_query(level, keyword, limit);
    let page = bern::logs::query(&filter);
    let entries: Vec<RuntimeLogEntry> = page
        .entries
        .into_iter()
        .map(|entry| {
            let raw_line = entry.format_line();
            let entry_level = from_bern_log_level(entry.level);
            let level_label = runtime_log_level_label(&entry_level).to_string();
            RuntimeLogEntry {
                seq: entry.seq.min(i64::MAX as u64) as i64,
                time: format_runtime_log_time(entry.timestamp_ms),
                level: entry_level,
                level_label,
                source: entry.source.as_str().to_string(),
                target: entry.target,
                message: entry.message,
                raw_line,
            }
        })
        .collect();
    let latest_seq = entries.last().map(|entry| entry.seq).unwrap_or(0);
    let has_entries = !entries.is_empty();
    RuntimeLogSnapshot {
        entries,
        latest_seq,
        dropped: page.dropped.min(i64::MAX as u64) as i64,
        has_entries,
    }
}

pub(crate) fn to_bern_log_level(level: &RuntimeLogLevel) -> bern::logs::Level {
    match level {
        RuntimeLogLevel::Trace => bern::logs::Level::Trace,
        RuntimeLogLevel::Debug => bern::logs::Level::Debug,
        RuntimeLogLevel::Info => bern::logs::Level::Info,
        RuntimeLogLevel::Warn => bern::logs::Level::Warn,
        RuntimeLogLevel::Error => bern::logs::Level::Error,
    }
}

pub(crate) fn from_bern_log_level(level: bern::logs::Level) -> RuntimeLogLevel {
    match level {
        bern::logs::Level::Trace => RuntimeLogLevel::Trace,
        bern::logs::Level::Debug => RuntimeLogLevel::Debug,
        bern::logs::Level::Info => RuntimeLogLevel::Info,
        bern::logs::Level::Warn => RuntimeLogLevel::Warn,
        bern::logs::Level::Error => RuntimeLogLevel::Error,
    }
}

fn runtime_log_level_label(level: &RuntimeLogLevel) -> &'static str {
    match level {
        RuntimeLogLevel::Trace => "TRACE",
        RuntimeLogLevel::Debug => "DEBUG",
        RuntimeLogLevel::Info => "INFO",
        RuntimeLogLevel::Warn => "WARN",
        RuntimeLogLevel::Error => "ERROR",
    }
}

pub(crate) fn runtime_log_query(
    level: RuntimeLogLevel,
    keyword: &str,
    limit: i64,
) -> bern::logs::LogQuery {
    let clamped = limit.clamp(1, 2_000) as usize;
    let mut query = bern::logs::LogQuery::tail(clamped).min_level(to_bern_log_level(&level));
    let trimmed = keyword.trim();
    if !trimmed.is_empty() {
        query = query.keyword(trimmed);
    }
    query
}

fn format_runtime_log_time(timestamp_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(timestamp_ms)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%H:%M:%S%.3f")
                .to_string()
        })
        .unwrap_or_else(|| timestamp_ms.to_string())
}

/// A place in a list, which starts at 0.
fn place(index: i64) -> Result<usize, CommandError> {
    usize::try_from(index).map_err(|_| CommandError::new("invalid_index", "the index starts at 0"))
}

#[cfg(test)]
pub(crate) fn live_test_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::OnceLock;
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use enji::{Commands, Engine};

    #[test]
    fn noop_command_and_live_sync_report_exact_dirty_fields() {
        let _guard = live_test_lock();
        let mut engine = EnjiEngine::default();
        let (tx, _rx) = mpsc::unbounded_channel();
        engine.jobs = Some(tx);
        engine.changed.store(false, Ordering::Release);

        // Async-submitted commands like `page_changed` do not mutate `self.state`
        // synchronously, so `invoked_fields` short-circuits via `Some(vec![])`.
        engine.page_changed(false).unwrap();
        assert_eq!(engine.take_dirty_fields(), Some(Vec::new()));

        // A live-only stream update reports only the changed stream fields,
        // and a subsequent unchanged wake reports empty dirty fields.
        enji_kit::live::update(|live| {
            live.progress = 0.25;
            live.elapsed = "0:45".into();
        });
        engine.wake();
        assert!(!engine.quiet());
        let dirty = engine.take_dirty_fields().unwrap();
        assert_eq!(
            dirty,
            vec![enji::field_index::PROGRESS, enji::field_index::ELAPSED]
        );

        engine.wake();
        assert!(engine.quiet());
        assert_eq!(engine.take_dirty_fields(), Some(Vec::new()));

        enji_kit::live::update(|live| {
            live.progress = 0.0;
            live.elapsed = "0:00".into();
        });
    }

    #[test]
    fn runtime_logs_query_and_commands_track_dirty_fields() {
        let _guard = live_test_lock();
        let prev_level = bern::logs::level();
        bern::logs::clear();
        bern::logs::set_level(bern::logs::Level::Info);

        let mut engine = EnjiEngine::default();
        let (tx, _rx) = mpsc::unbounded_channel();
        engine.jobs = Some(tx);
        engine.changed.store(false, Ordering::Release);
        let _ = engine.take_dirty_fields();

        engine
            .set_runtime_log_level(RuntimeLogLevel::Debug)
            .unwrap();
        assert_eq!(engine.state().runtime_log_level, RuntimeLogLevel::Debug);
        assert_eq!(bern::logs::level(), bern::logs::Level::Debug);
        assert_eq!(
            engine.take_dirty_fields(),
            Some(vec![enji::field_index::RUNTIME_LOG_LEVEL])
        );

        bern::logs::write(
            bern::logs::Level::Warn,
            "enji.test",
            "runtime log integration test message",
        );
        engine.wake();
        assert!(!engine.quiet());
        assert_eq!(
            engine.take_dirty_fields(),
            Some(vec![enji::field_index::RUNTIME_LOG_REVISION])
        );

        let filtered = build_runtime_log_snapshot(RuntimeLogLevel::Warn, "integration test", 50);
        assert!(filtered.has_entries);
        assert_eq!(filtered.entries.len(), 1);
        assert_eq!(filtered.entries[0].level_label, "WARN");
        assert_eq!(filtered.entries[0].target, "enji.test");
        assert_eq!(filtered.latest_seq, filtered.entries[0].seq);
        assert!(
            filtered.entries[0]
                .raw_line
                .contains("runtime log integration test message")
        );

        engine.clear_runtime_logs().unwrap();
        assert_eq!(
            engine.take_dirty_fields(),
            Some(vec![enji::field_index::RUNTIME_LOG_REVISION])
        );
        let empty = build_runtime_log_snapshot(RuntimeLogLevel::Trace, "", 50);
        assert!(!empty.has_entries);
        assert_eq!(empty.latest_seq, 0);

        bern::logs::set_level(prev_level);
    }
}
