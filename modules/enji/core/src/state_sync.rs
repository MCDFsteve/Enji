//! Incremental dirty-domain synchronization between the worker's shared state
//! and `EnjiEngine`'s published state, recording exact `enji::field_index::*`
//! dirty indices for Bern's field-level `take_dirty_fields()` publisher.
//!
//! Avoids cloning large `Vec` fields (`local`, `opened_songs`, `queue`,
//! `history`, `album_songs`, `artist_songs`, `user_top_songs`, `lyrics`,
//! `font_options`, etc.) whenever they did not change, and updates lyric line
//! `current`/`blur` flags in place on line transitions with zero string clones.

use enji_protocol::enji::{State, field_index as F};

/// Only lyric line progress (`line`, `lyrics[*].current/blur`, `lyrics_near`,
/// `lyric_now*`, `lyric_next*`, `scroll_to`, `scroll_tick`, `browsing`,
/// `mini_lyric_text`) changed.
pub(crate) const DIRTY_LYRICS_LINE: u32 = 1 << 0;
/// Only lightweight scalar / small string / option fields changed; heavy `Vec`
/// collections were not touched.
pub(crate) const DIRTY_SCALARS: u32 = 1 << 1;
/// General state update: sync lightweight fields and only clone heavy `Vec`
/// collections whose contents actually changed.
pub(crate) const DIRTY_AUTO: u32 = 1 << 2;

pub(crate) struct SharedState {
    pub(crate) state: State,
    dirty: u32,
}

impl SharedState {
    pub(crate) fn new(state: State) -> Self {
        Self { state, dirty: DIRTY_AUTO }
    }

    #[inline]
    pub(crate) fn mark(&mut self, mask: u32) {
        self.dirty |= mask;
    }

    #[cfg(test)]
    pub(crate) fn dirty_mask(&self) -> u32 {
        self.dirty
    }

    /// Apply pending dirty updates from `self.state` into `dst`, pushing the
    /// exact `enji::field_index::*` of every modified field into `dirty_out`,
    /// and clear the dirty mask. Returns `true` if at least one field changed.
    pub(crate) fn sync_into(&mut self, dst: &mut State, dirty_out: &mut Vec<usize>) -> bool {
        let mask = self.dirty;
        if mask == 0 {
            return false;
        }
        self.dirty = 0;

        let before = dirty_out.len();
        if mask == DIRTY_LYRICS_LINE {
            sync_lyrics_line(&self.state, dst, dirty_out);
            return dirty_out.len() > before;
        }

        let check_vecs = (mask & DIRTY_AUTO) != 0;
        sync_fields(&self.state, dst, check_vecs, dirty_out);
        if (mask & DIRTY_LYRICS_LINE) != 0 && !check_vecs {
            sync_lyrics_line(&self.state, dst, dirty_out);
        }
        dirty_out.len() > before
    }
}

#[inline]
fn sync_eq<T: PartialEq + Clone>(
    dst: &mut T,
    src: &T,
    field: usize,
    dirty: &mut Vec<usize>,
) {
    if dst != src {
        dst.clone_from(src);
        dirty.push(field);
    }
}

#[inline]
fn sync_copy<T: PartialEq + Copy>(
    dst: &mut T,
    src: T,
    field: usize,
    dirty: &mut Vec<usize>,
) {
    if *dst != src {
        *dst = src;
        dirty.push(field);
    }
}

#[inline]
fn sync_f64(dst: &mut f64, src: f64, field: usize, dirty: &mut Vec<usize>) {
    if dst.to_bits() != src.to_bits() {
        *dst = src;
        dirty.push(field);
    }
}

fn sync_lyrics_line(src: &State, dst: &mut State, dirty: &mut Vec<usize>) {
    sync_copy(&mut dst.line, src.line, F::LINE, dirty);
    sync_copy(&mut dst.scroll_to, src.scroll_to, F::SCROLL_TO, dirty);
    sync_copy(&mut dst.scroll_tick, src.scroll_tick, F::SCROLL_TICK, dirty);
    sync_copy(&mut dst.browsing, src.browsing, F::BROWSING, dirty);
    sync_eq(&mut dst.lyric_now, &src.lyric_now, F::LYRIC_NOW, dirty);
    sync_eq(&mut dst.lyric_now_path, &src.lyric_now_path, F::LYRIC_NOW_PATH, dirty);
    sync_eq(&mut dst.lyric_now_ruby, &src.lyric_now_ruby, F::LYRIC_NOW_RUBY, dirty);
    sync_eq(
        &mut dst.lyric_now_translation,
        &src.lyric_now_translation,
        F::LYRIC_NOW_TRANSLATION,
        dirty,
    );
    sync_eq(&mut dst.lyric_next, &src.lyric_next, F::LYRIC_NEXT, dirty);
    sync_eq(&mut dst.lyric_next_ruby, &src.lyric_next_ruby, F::LYRIC_NEXT_RUBY, dirty);
    sync_eq(&mut dst.mini_lyric_text, &src.mini_lyric_text, F::MINI_LYRIC_TEXT, dirty);
    sync_f64(
        &mut dst.mini_lyric_duration,
        src.mini_lyric_duration,
        F::MINI_LYRIC_DURATION,
        dirty,
    );
    sync_eq(&mut dst.mini_lyric_key, &src.mini_lyric_key, F::MINI_LYRIC_KEY, dirty);
    sync_eq(&mut dst.lyrics_near, &src.lyrics_near, F::LYRICS_NEAR, dirty);

    if dst.lyrics.len() == src.lyrics.len()
        && dst
            .lyrics
            .iter()
            .zip(src.lyrics.iter())
            .all(|(a, b)| a.key == b.key)
    {
        let mut lyrics_changed = false;
        for (d, s) in dst.lyrics.iter_mut().zip(src.lyrics.iter()) {
            if d.current != s.current || d.blur.to_bits() != s.blur.to_bits() {
                d.current = s.current;
                d.blur = s.blur;
                lyrics_changed = true;
            }
        }
        if lyrics_changed {
            dirty.push(F::LYRICS);
        }
    } else {
        dst.lyrics.clone_from(&src.lyrics);
        dirty.push(F::LYRICS);
    }
}

/// Exhaustive field-by-field sync: destructuring `State` guarantees at compile
/// time that newly added protocol fields cannot be silently omitted.
fn sync_fields(src: &State, dst: &mut State, check_vecs: bool, dirty: &mut Vec<usize>) {
    let State {
        login,
        nickname,
        avatar,
        member,
        qr,
        scanner,
        scanner_avatar,
        saves_code,
        code_saved,
        save_error,
        accounts,
        accounts_count,
        profile_edit_open,
        profile_gender,
        account_busy,
        account_notice,
        playlist_edit_open,
        playlist_edit_busy,
        playlist_edit_notice,
        mine,
        liked_list,
        created,
        has_created,
        collected,
        has_collected,
        collected_albums,
        has_collected_albums,
        local_liked_list,
        local_playlists,
        has_local_playlists,
        default_playlist,
        detail,
        overlay_detail,
        detail_overlay,
        detail_nav_tick,
        artist_picker_open,
        artist_picker_items,
        album,
        album_scroll_key,
        album_songs,
        album_description,
        album_artist,
        album_meta,
        album_loading,
        album_subscribed,
        album_sub_busy,
        album_comments_open,
        album_comments,
        album_has_comments,
        album_comments_total,
        album_comments_loading,
        album_comments_more,
        artist,
        artist_scroll_key,
        artist_songs,
        artist_albums,
        artist_description,
        artist_loading,
        user,
        user_scroll_key,
        user_level,
        user_follows,
        user_followeds,
        user_listen_songs,
        user_years,
        user_created_playlists,
        user_has_created_playlists,
        user_subscribed_playlists,
        user_has_subscribed_playlists,
        user_top_songs,
        user_has_top_songs,
        user_loading,
        user_error,
        opened,
        opened_scroll_key,
        opened_songs,
        opened_description,
        opened_loading,
        opened_more,
        opened_loaded,
        opened_total,
        opened_owner_id,
        opened_owner,
        opened_owner_avatar,
        opened_meta,
        opened_owned,
        opened_is_default,
        detail_default_library,
        library_page_active,
        opened_has_current,
        opened_locate_index,
        opened_locate_tick,
        opened_locating,
        order,
        order_reversed,
        show_plays,
        local,
        has_local,
        local_count,
        local_hours,
        local_minutes,
        folders,
        has_folders,
        scanning,
        scan_done,
        scan_total,
        auto_matching,
        match_done,
        match_total,
        matching,
        match_candidates,
        match_loading,
        has_match_candidates,
        phone_folder,
        history,
        has_history,
        adding,
        deleting,
        delete_download_url,
        delete_download_title,
        delete_download_open,
        naming,
        naming_local,
        current,
        current_id,
        current_liked,
        queue,
        queue_at,
        mode,
        playing,
        buffering,
        preview,
        sleep_timer_active,
        sleep_timer_end_of_track,
        sleep_timer_minutes,
        sleep_timer_countdown,
        profile,
        account_scroll_key,
        listen_years,
        has_listen_years,
        top_songs,
        has_top_songs,
        top_range,
        medals,
        has_medals,
        medal_count,
        annual_report,
        on_close,
        desktop,
        report_url,
        cookie_file,
        cookie_domain,
        report_agent,
        report_close,
        report_init_script,
        plugins_open,
        plugins,
        has_plugins,
        has_gain_plugins,
        has_track_actions,
        has_player_actions,
        plugin_action_song,
        plugin_action_player,
        plugin_action_token,
        offers,
        has_offers,
        offers_loading,
        downloads,
        has_downloads,
        current_downloading,
        current_download,
        format,
        lyric_now,
        lyric_now_path,
        lyric_now_ruby,
        lyric_now_translation,
        lyric_next,
        lyric_next_ruby,
        total,
        progress,
        elapsed,
        lyric_lit,
        lyric_clock,
        lyric_since,
        cover_pulse_soft,
        cover_pulse,
        cover_pulse_strong,
        volume,
        lyrics,
        lyrics_near,
        has_lyrics,
        line,
        scroll_to,
        scroll_tick,
        browsing,
        panel,
        panel_open,
        comments_enabled,
        details_enabled,
        comments,
        comments_total,
        comments_loading,
        comments_more,
        details,
        details_loading,
        loudness_enabled,
        loudness_provider,
        netease,
        online_info,
        report_listening,
        heart_mode,
        fm,
        fm_on_start,
        fm_opened,
        android,
        windows,
        linux,
        usb_exclusive,
        usb_available,
        usb_plugged,
        usb_refused,
        usb_format,
        together,
        together_open,
        together_room,
        together_busy,
        together_struggling,
        together_users,
        together_alone,
        together_link,
        quality,
        show_translation,
        show_furigana,
        lyric_size,
        lyric_align,
        lyric_metrics,
        backdrop,
        cover_glow,
        low_power,
        show_format,
        cover_lyrics,
        word_lyrics,
        hot_search,
        desktop_lyrics,
        desktop_lyrics_locked,
        desktop_lyrics_supported,
        desktop_style_supported,
        desktop_style,
        bern_credit,
        bern_link_supported,
        github_link_supported,
        external_ai_available,
        auto_check_updates,
        update_checking,
        update_available,
        update_badge,
        update_modal_open,
        update_version,
        update_notes,
        update_url,
        update_can_download,
        update_asset_name,
        update_asset_size,
        update_stage,
        update_progress,
        update_downloaded_bytes,
        update_progress_text,
        update_status_text,
        update_download_label,
        update_action_label,
        update_saved_path,
        speaker_lyrics,
        phone,
        appearance,
        web_ui_available,
        real_ip_enabled,
        real_ip,
        web_ui_enabled,
        web_ui_port,
        web_ui_running,
        web_ui_local_url,
        web_ui_lan_url,
        web_ui_qr,
        web_ui_can_open,
        web_ui_error,
        notice,
        notice_key,
        has_notice,
        error,
        error_key,
        has_error,
        folder_refused,
        folder_refused_key,
        play_next_count,
        mini_window_supported,
        mini_window,
        mini_window_blur,
        mini_window_snap,
        mini_window_theme,
        mini_window_lyric_effect,
        mini_volume_open,
        mini_playlist_open,
        mini_playlist_scroll_tick,
        mini_height,
        mini_backdrop,
        mini_appearance,
        mini_lyric_effect_name,
        mini_lyric_size,
        mini_lyric_opacity,
        mini_lyric_text,
        mini_lyric_duration,
        mini_lyric_key,
        mini_queue,
        mini_has_queue,
        ui_font,
        lyric_font,
        track_font,
        fonts_available,
        font_options,
        custom_fonts,
        has_custom_fonts,
        runtime_log_revision,
        runtime_log_level,
        keys,
        default_keys,
        keys_changed,
        global_shortcuts_supported,
        global_shortcuts_enabled,
        global_keys,
        default_global_keys,
        global_keys_changed,
        shortcut_notice,
        shortcut_notice_key,
    } = dst;

    // `#[stream]` fields live exclusively in `enji_kit::live` and are synced
    // with exact dirty tracking by `EnjiEngine::sync_live`; runtime log
    // metadata is owned exclusively by `EnjiEngine::sync_logs`. Never
    // overwrite them with stale defaults from `SharedState`.
    let _ = (
        progress,
        elapsed,
        lyric_lit,
        lyric_clock,
        lyric_since,
        cover_pulse_soft,
        cover_pulse,
        cover_pulse_strong,
        runtime_log_revision,
        runtime_log_level,
    );

    // Lightweight scalars, enums, strings, and small options.
    sync_eq(login, &src.login, F::LOGIN, dirty);
    sync_eq(nickname, &src.nickname, F::NICKNAME, dirty);
    sync_eq(avatar, &src.avatar, F::AVATAR, dirty);
    sync_copy(member, src.member, F::MEMBER, dirty);
    sync_eq(qr, &src.qr, F::QR, dirty);
    sync_eq(scanner, &src.scanner, F::SCANNER, dirty);
    sync_eq(scanner_avatar, &src.scanner_avatar, F::SCANNER_AVATAR, dirty);
    sync_copy(saves_code, src.saves_code, F::SAVES_CODE, dirty);
    sync_copy(code_saved, src.code_saved, F::CODE_SAVED, dirty);
    sync_eq(save_error, &src.save_error, F::SAVE_ERROR, dirty);
    sync_copy(accounts_count, src.accounts_count, F::ACCOUNTS_COUNT, dirty);
    sync_copy(profile_edit_open, src.profile_edit_open, F::PROFILE_EDIT_OPEN, dirty);
    sync_copy(profile_gender, src.profile_gender, F::PROFILE_GENDER, dirty);
    sync_copy(account_busy, src.account_busy, F::ACCOUNT_BUSY, dirty);
    sync_eq(account_notice, &src.account_notice, F::ACCOUNT_NOTICE, dirty);
    sync_copy(playlist_edit_open, src.playlist_edit_open, F::PLAYLIST_EDIT_OPEN, dirty);
    sync_copy(playlist_edit_busy, src.playlist_edit_busy, F::PLAYLIST_EDIT_BUSY, dirty);
    sync_eq(playlist_edit_notice, &src.playlist_edit_notice, F::PLAYLIST_EDIT_NOTICE, dirty);
    sync_eq(liked_list, &src.liked_list, F::LIKED_LIST, dirty);
    sync_copy(has_created, src.has_created, F::HAS_CREATED, dirty);
    sync_copy(has_collected, src.has_collected, F::HAS_COLLECTED, dirty);
    sync_copy(
        has_collected_albums,
        src.has_collected_albums,
        F::HAS_COLLECTED_ALBUMS,
        dirty,
    );
    sync_eq(local_liked_list, &src.local_liked_list, F::LOCAL_LIKED_LIST, dirty);
    sync_copy(
        has_local_playlists,
        src.has_local_playlists,
        F::HAS_LOCAL_PLAYLISTS,
        dirty,
    );
    sync_copy(default_playlist, src.default_playlist, F::DEFAULT_PLAYLIST, dirty);
    sync_eq(detail, &src.detail, F::DETAIL, dirty);
    sync_eq(overlay_detail, &src.overlay_detail, F::OVERLAY_DETAIL, dirty);
    sync_copy(detail_overlay, src.detail_overlay, F::DETAIL_OVERLAY, dirty);
    sync_copy(detail_nav_tick, src.detail_nav_tick, F::DETAIL_NAV_TICK, dirty);
    sync_copy(artist_picker_open, src.artist_picker_open, F::ARTIST_PICKER_OPEN, dirty);
    sync_eq(album, &src.album, F::ALBUM, dirty);
    sync_eq(album_scroll_key, &src.album_scroll_key, F::ALBUM_SCROLL_KEY, dirty);
    sync_eq(album_description, &src.album_description, F::ALBUM_DESCRIPTION, dirty);
    sync_eq(album_artist, &src.album_artist, F::ALBUM_ARTIST, dirty);
    sync_eq(album_meta, &src.album_meta, F::ALBUM_META, dirty);
    sync_copy(album_loading, src.album_loading, F::ALBUM_LOADING, dirty);
    sync_copy(album_subscribed, src.album_subscribed, F::ALBUM_SUBSCRIBED, dirty);
    sync_copy(album_sub_busy, src.album_sub_busy, F::ALBUM_SUB_BUSY, dirty);
    sync_copy(
        album_comments_open,
        src.album_comments_open,
        F::ALBUM_COMMENTS_OPEN,
        dirty,
    );
    sync_copy(
        album_has_comments,
        src.album_has_comments,
        F::ALBUM_HAS_COMMENTS,
        dirty,
    );
    sync_copy(
        album_comments_total,
        src.album_comments_total,
        F::ALBUM_COMMENTS_TOTAL,
        dirty,
    );
    sync_copy(
        album_comments_loading,
        src.album_comments_loading,
        F::ALBUM_COMMENTS_LOADING,
        dirty,
    );
    sync_copy(
        album_comments_more,
        src.album_comments_more,
        F::ALBUM_COMMENTS_MORE,
        dirty,
    );
    sync_eq(artist, &src.artist, F::ARTIST, dirty);
    sync_eq(artist_scroll_key, &src.artist_scroll_key, F::ARTIST_SCROLL_KEY, dirty);
    sync_eq(artist_description, &src.artist_description, F::ARTIST_DESCRIPTION, dirty);
    sync_copy(artist_loading, src.artist_loading, F::ARTIST_LOADING, dirty);
    sync_eq(user, &src.user, F::USER, dirty);
    sync_eq(user_scroll_key, &src.user_scroll_key, F::USER_SCROLL_KEY, dirty);
    sync_copy(user_level, src.user_level, F::USER_LEVEL, dirty);
    sync_eq(user_follows, &src.user_follows, F::USER_FOLLOWS, dirty);
    sync_eq(user_followeds, &src.user_followeds, F::USER_FOLLOWEDS, dirty);
    sync_eq(user_listen_songs, &src.user_listen_songs, F::USER_LISTEN_SONGS, dirty);
    sync_eq(user_years, &src.user_years, F::USER_YEARS, dirty);
    sync_copy(
        user_has_created_playlists,
        src.user_has_created_playlists,
        F::USER_HAS_CREATED_PLAYLISTS,
        dirty,
    );
    sync_copy(
        user_has_subscribed_playlists,
        src.user_has_subscribed_playlists,
        F::USER_HAS_SUBSCRIBED_PLAYLISTS,
        dirty,
    );
    sync_copy(user_has_top_songs, src.user_has_top_songs, F::USER_HAS_TOP_SONGS, dirty);
    sync_copy(user_loading, src.user_loading, F::USER_LOADING, dirty);
    sync_eq(user_error, &src.user_error, F::USER_ERROR, dirty);
    sync_eq(opened, &src.opened, F::OPENED, dirty);
    sync_eq(opened_scroll_key, &src.opened_scroll_key, F::OPENED_SCROLL_KEY, dirty);
    sync_eq(opened_description, &src.opened_description, F::OPENED_DESCRIPTION, dirty);
    sync_copy(opened_loading, src.opened_loading, F::OPENED_LOADING, dirty);
    sync_copy(opened_more, src.opened_more, F::OPENED_MORE, dirty);
    sync_copy(opened_loaded, src.opened_loaded, F::OPENED_LOADED, dirty);
    sync_copy(opened_total, src.opened_total, F::OPENED_TOTAL, dirty);
    sync_copy(opened_owner_id, src.opened_owner_id, F::OPENED_OWNER_ID, dirty);
    sync_eq(opened_owner, &src.opened_owner, F::OPENED_OWNER, dirty);
    sync_eq(opened_owner_avatar, &src.opened_owner_avatar, F::OPENED_OWNER_AVATAR, dirty);
    sync_eq(opened_meta, &src.opened_meta, F::OPENED_META, dirty);
    sync_copy(opened_owned, src.opened_owned, F::OPENED_OWNED, dirty);
    sync_copy(opened_is_default, src.opened_is_default, F::OPENED_IS_DEFAULT, dirty);
    sync_copy(detail_default_library, src.detail_default_library, F::DETAIL_DEFAULT_LIBRARY, dirty);
    sync_copy(library_page_active, src.library_page_active, F::LIBRARY_PAGE_ACTIVE, dirty);
    sync_copy(opened_has_current, src.opened_has_current, F::OPENED_HAS_CURRENT, dirty);
    sync_copy(opened_locate_index, src.opened_locate_index, F::OPENED_LOCATE_INDEX, dirty);
    sync_copy(opened_locate_tick, src.opened_locate_tick, F::OPENED_LOCATE_TICK, dirty);
    sync_copy(opened_locating, src.opened_locating, F::OPENED_LOCATING, dirty);
    sync_eq(order, &src.order, F::ORDER, dirty);
    sync_copy(order_reversed, src.order_reversed, F::ORDER_REVERSED, dirty);
    sync_copy(show_plays, src.show_plays, F::SHOW_PLAYS, dirty);
    sync_copy(has_local, src.has_local, F::HAS_LOCAL, dirty);
    sync_copy(local_count, src.local_count, F::LOCAL_COUNT, dirty);
    sync_copy(local_hours, src.local_hours, F::LOCAL_HOURS, dirty);
    sync_copy(local_minutes, src.local_minutes, F::LOCAL_MINUTES, dirty);
    sync_copy(has_folders, src.has_folders, F::HAS_FOLDERS, dirty);
    sync_copy(scanning, src.scanning, F::SCANNING, dirty);
    sync_copy(scan_done, src.scan_done, F::SCAN_DONE, dirty);
    sync_copy(scan_total, src.scan_total, F::SCAN_TOTAL, dirty);
    sync_copy(auto_matching, src.auto_matching, F::AUTO_MATCHING, dirty);
    sync_copy(match_done, src.match_done, F::MATCH_DONE, dirty);
    sync_copy(match_total, src.match_total, F::MATCH_TOTAL, dirty);
    sync_eq(matching, &src.matching, F::MATCHING, dirty);
    sync_copy(match_loading, src.match_loading, F::MATCH_LOADING, dirty);
    sync_copy(has_match_candidates, src.has_match_candidates, F::HAS_MATCH_CANDIDATES, dirty);
    sync_eq(phone_folder, &src.phone_folder, F::PHONE_FOLDER, dirty);
    sync_copy(has_history, src.has_history, F::HAS_HISTORY, dirty);
    sync_eq(adding, &src.adding, F::ADDING, dirty);
    sync_eq(deleting, &src.deleting, F::DELETING, dirty);
    sync_eq(delete_download_url, &src.delete_download_url, F::DELETE_DOWNLOAD_URL, dirty);
    sync_eq(delete_download_title, &src.delete_download_title, F::DELETE_DOWNLOAD_TITLE, dirty);
    sync_copy(delete_download_open, src.delete_download_open, F::DELETE_DOWNLOAD_OPEN, dirty);
    sync_copy(naming, src.naming, F::NAMING, dirty);
    sync_copy(naming_local, src.naming_local, F::NAMING_LOCAL, dirty);
    sync_eq(current, &src.current, F::CURRENT, dirty);
    sync_copy(current_id, src.current_id, F::CURRENT_ID, dirty);
    sync_copy(current_liked, src.current_liked, F::CURRENT_LIKED, dirty);
    sync_copy(queue_at, src.queue_at, F::QUEUE_AT, dirty);
    sync_eq(mode, &src.mode, F::MODE, dirty);
    sync_copy(playing, src.playing, F::PLAYING, dirty);
    sync_copy(buffering, src.buffering, F::BUFFERING, dirty);
    sync_copy(preview, src.preview, F::PREVIEW, dirty);
    sync_copy(sleep_timer_active, src.sleep_timer_active, F::SLEEP_TIMER_ACTIVE, dirty);
    sync_copy(
        sleep_timer_end_of_track,
        src.sleep_timer_end_of_track,
        F::SLEEP_TIMER_END_OF_TRACK,
        dirty,
    );
    sync_copy(sleep_timer_minutes, src.sleep_timer_minutes, F::SLEEP_TIMER_MINUTES, dirty);
    sync_eq(sleep_timer_countdown, &src.sleep_timer_countdown, F::SLEEP_TIMER_COUNTDOWN, dirty);
    sync_eq(profile, &src.profile, F::PROFILE, dirty);
    sync_eq(account_scroll_key, &src.account_scroll_key, F::ACCOUNT_SCROLL_KEY, dirty);
    sync_copy(has_listen_years, src.has_listen_years, F::HAS_LISTEN_YEARS, dirty);
    sync_copy(has_top_songs, src.has_top_songs, F::HAS_TOP_SONGS, dirty);
    sync_eq(top_range, &src.top_range, F::TOP_RANGE, dirty);
    sync_copy(has_medals, src.has_medals, F::HAS_MEDALS, dirty);
    sync_copy(medal_count, src.medal_count, F::MEDAL_COUNT, dirty);
    sync_copy(annual_report, src.annual_report, F::ANNUAL_REPORT, dirty);
    sync_eq(on_close, &src.on_close, F::ON_CLOSE, dirty);
    sync_copy(desktop, src.desktop, F::DESKTOP, dirty);
    sync_eq(report_url, &src.report_url, F::REPORT_URL, dirty);
    sync_eq(cookie_file, &src.cookie_file, F::COOKIE_FILE, dirty);
    sync_eq(cookie_domain, &src.cookie_domain, F::COOKIE_DOMAIN, dirty);
    sync_eq(report_agent, &src.report_agent, F::REPORT_AGENT, dirty);
    sync_eq(report_close, &src.report_close, F::REPORT_CLOSE, dirty);
    sync_eq(report_init_script, &src.report_init_script, F::REPORT_INIT_SCRIPT, dirty);
    sync_copy(plugins_open, src.plugins_open, F::PLUGINS_OPEN, dirty);
    sync_copy(has_plugins, src.has_plugins, F::HAS_PLUGINS, dirty);
    sync_copy(has_gain_plugins, src.has_gain_plugins, F::HAS_GAIN_PLUGINS, dirty);
    sync_copy(has_track_actions, src.has_track_actions, F::HAS_TRACK_ACTIONS, dirty);
    sync_copy(has_player_actions, src.has_player_actions, F::HAS_PLAYER_ACTIONS, dirty);
    sync_eq(plugin_action_song, &src.plugin_action_song, F::PLUGIN_ACTION_SONG, dirty);
    sync_copy(plugin_action_player, src.plugin_action_player, F::PLUGIN_ACTION_PLAYER, dirty);
    sync_copy(plugin_action_token, src.plugin_action_token, F::PLUGIN_ACTION_TOKEN, dirty);
    sync_copy(has_offers, src.has_offers, F::HAS_OFFERS, dirty);
    sync_copy(offers_loading, src.offers_loading, F::OFFERS_LOADING, dirty);
    sync_copy(has_downloads, src.has_downloads, F::HAS_DOWNLOADS, dirty);
    sync_copy(current_downloading, src.current_downloading, F::CURRENT_DOWNLOADING, dirty);
    sync_f64(current_download, src.current_download, F::CURRENT_DOWNLOAD, dirty);
    sync_eq(format, &src.format, F::FORMAT, dirty);
    sync_eq(lyric_now, &src.lyric_now, F::LYRIC_NOW, dirty);
    sync_eq(lyric_now_path, &src.lyric_now_path, F::LYRIC_NOW_PATH, dirty);
    sync_eq(lyric_now_ruby, &src.lyric_now_ruby, F::LYRIC_NOW_RUBY, dirty);
    sync_eq(lyric_now_translation, &src.lyric_now_translation, F::LYRIC_NOW_TRANSLATION, dirty);
    sync_eq(lyric_next, &src.lyric_next, F::LYRIC_NEXT, dirty);
    sync_eq(lyric_next_ruby, &src.lyric_next_ruby, F::LYRIC_NEXT_RUBY, dirty);
    sync_eq(total, &src.total, F::TOTAL, dirty);
    sync_f64(volume, src.volume, F::VOLUME, dirty);
    sync_copy(has_lyrics, src.has_lyrics, F::HAS_LYRICS, dirty);
    sync_copy(line, src.line, F::LINE, dirty);
    sync_copy(scroll_to, src.scroll_to, F::SCROLL_TO, dirty);
    sync_copy(scroll_tick, src.scroll_tick, F::SCROLL_TICK, dirty);
    sync_copy(browsing, src.browsing, F::BROWSING, dirty);
    sync_eq(panel, &src.panel, F::PANEL, dirty);
    sync_copy(panel_open, src.panel_open, F::PANEL_OPEN, dirty);
    sync_copy(comments_enabled, src.comments_enabled, F::COMMENTS_ENABLED, dirty);
    sync_copy(details_enabled, src.details_enabled, F::DETAILS_ENABLED, dirty);
    sync_copy(comments_total, src.comments_total, F::COMMENTS_TOTAL, dirty);
    sync_copy(comments_loading, src.comments_loading, F::COMMENTS_LOADING, dirty);
    sync_copy(comments_more, src.comments_more, F::COMMENTS_MORE, dirty);
    sync_eq(details, &src.details, F::DETAILS, dirty);
    sync_copy(details_loading, src.details_loading, F::DETAILS_LOADING, dirty);
    sync_copy(loudness_enabled, src.loudness_enabled, F::LOUDNESS_ENABLED, dirty);
    sync_eq(loudness_provider, &src.loudness_provider, F::LOUDNESS_PROVIDER, dirty);
    sync_copy(netease, src.netease, F::NETEASE, dirty);
    sync_copy(online_info, src.online_info, F::ONLINE_INFO, dirty);
    sync_copy(report_listening, src.report_listening, F::REPORT_LISTENING, dirty);
    sync_copy(heart_mode, src.heart_mode, F::HEART_MODE, dirty);
    sync_copy(fm, src.fm, F::FM, dirty);
    sync_copy(fm_on_start, src.fm_on_start, F::FM_ON_START, dirty);
    sync_copy(fm_opened, src.fm_opened, F::FM_OPENED, dirty);
    sync_copy(android, src.android, F::ANDROID, dirty);
    sync_copy(windows, src.windows, F::WINDOWS, dirty);
    sync_copy(linux, src.linux, F::LINUX, dirty);
    sync_copy(usb_exclusive, src.usb_exclusive, F::USB_EXCLUSIVE, dirty);
    sync_copy(usb_available, src.usb_available, F::USB_AVAILABLE, dirty);
    sync_copy(usb_plugged, src.usb_plugged, F::USB_PLUGGED, dirty);
    sync_copy(usb_refused, src.usb_refused, F::USB_REFUSED, dirty);
    sync_eq(usb_format, &src.usb_format, F::USB_FORMAT, dirty);
    sync_copy(together, src.together, F::TOGETHER, dirty);
    sync_copy(together_open, src.together_open, F::TOGETHER_OPEN, dirty);
    sync_eq(together_room, &src.together_room, F::TOGETHER_ROOM, dirty);
    sync_copy(together_busy, src.together_busy, F::TOGETHER_BUSY, dirty);
    sync_copy(together_struggling, src.together_struggling, F::TOGETHER_STRUGGLING, dirty);
    sync_copy(together_alone, src.together_alone, F::TOGETHER_ALONE, dirty);
    sync_eq(together_link, &src.together_link, F::TOGETHER_LINK, dirty);
    sync_eq(quality, &src.quality, F::QUALITY, dirty);
    sync_copy(show_translation, src.show_translation, F::SHOW_TRANSLATION, dirty);
    sync_copy(show_furigana, src.show_furigana, F::SHOW_FURIGANA, dirty);
    sync_eq(lyric_size, &src.lyric_size, F::LYRIC_SIZE, dirty);
    sync_eq(lyric_align, &src.lyric_align, F::LYRIC_ALIGN, dirty);
    sync_eq(lyric_metrics, &src.lyric_metrics, F::LYRIC_METRICS, dirty);
    sync_copy(backdrop, src.backdrop, F::BACKDROP, dirty);
    sync_copy(cover_glow, src.cover_glow, F::COVER_GLOW, dirty);
    sync_eq(low_power, &src.low_power, F::LOW_POWER, dirty);
    sync_copy(show_format, src.show_format, F::SHOW_FORMAT, dirty);
    sync_copy(cover_lyrics, src.cover_lyrics, F::COVER_LYRICS, dirty);
    sync_copy(word_lyrics, src.word_lyrics, F::WORD_LYRICS, dirty);
    sync_copy(hot_search, src.hot_search, F::HOT_SEARCH, dirty);
    sync_copy(desktop_lyrics, src.desktop_lyrics, F::DESKTOP_LYRICS, dirty);
    sync_copy(desktop_lyrics_locked, src.desktop_lyrics_locked, F::DESKTOP_LYRICS_LOCKED, dirty);
    sync_copy(
        desktop_lyrics_supported,
        src.desktop_lyrics_supported,
        F::DESKTOP_LYRICS_SUPPORTED,
        dirty,
    );
    sync_copy(
        desktop_style_supported,
        src.desktop_style_supported,
        F::DESKTOP_STYLE_SUPPORTED,
        dirty,
    );
    sync_eq(desktop_style, &src.desktop_style, F::DESKTOP_STYLE, dirty);
    sync_copy(bern_credit, src.bern_credit, F::BERN_CREDIT, dirty);
    sync_copy(bern_link_supported, src.bern_link_supported, F::BERN_LINK_SUPPORTED, dirty);
    sync_copy(github_link_supported, src.github_link_supported, F::GITHUB_LINK_SUPPORTED, dirty);
    sync_copy(
        external_ai_available,
        src.external_ai_available,
        F::EXTERNAL_AI_AVAILABLE,
        dirty,
    );
    sync_copy(
        auto_check_updates,
        src.auto_check_updates,
        F::AUTO_CHECK_UPDATES,
        dirty,
    );
    sync_copy(update_checking, src.update_checking, F::UPDATE_CHECKING, dirty);
    sync_copy(update_available, src.update_available, F::UPDATE_AVAILABLE, dirty);
    sync_copy(update_badge, src.update_badge, F::UPDATE_BADGE, dirty);
    sync_copy(update_modal_open, src.update_modal_open, F::UPDATE_MODAL_OPEN, dirty);
    sync_eq(update_version, &src.update_version, F::UPDATE_VERSION, dirty);
    sync_eq(update_notes, &src.update_notes, F::UPDATE_NOTES, dirty);
    sync_eq(update_url, &src.update_url, F::UPDATE_URL, dirty);
    sync_copy(
        update_can_download,
        src.update_can_download,
        F::UPDATE_CAN_DOWNLOAD,
        dirty,
    );
    sync_eq(
        update_asset_name,
        &src.update_asset_name,
        F::UPDATE_ASSET_NAME,
        dirty,
    );
    sync_copy(
        update_asset_size,
        src.update_asset_size,
        F::UPDATE_ASSET_SIZE,
        dirty,
    );
    sync_eq(update_stage, &src.update_stage, F::UPDATE_STAGE, dirty);
    sync_f64(update_progress, src.update_progress, F::UPDATE_PROGRESS, dirty);
    sync_copy(
        update_downloaded_bytes,
        src.update_downloaded_bytes,
        F::UPDATE_DOWNLOADED_BYTES,
        dirty,
    );
    sync_eq(
        update_progress_text,
        &src.update_progress_text,
        F::UPDATE_PROGRESS_TEXT,
        dirty,
    );
    sync_eq(
        update_status_text,
        &src.update_status_text,
        F::UPDATE_STATUS_TEXT,
        dirty,
    );
    sync_eq(
        update_download_label,
        &src.update_download_label,
        F::UPDATE_DOWNLOAD_LABEL,
        dirty,
    );
    sync_eq(
        update_action_label,
        &src.update_action_label,
        F::UPDATE_ACTION_LABEL,
        dirty,
    );
    sync_eq(
        update_saved_path,
        &src.update_saved_path,
        F::UPDATE_SAVED_PATH,
        dirty,
    );
    sync_copy(speaker_lyrics, src.speaker_lyrics, F::SPEAKER_LYRICS, dirty);
    sync_copy(phone, src.phone, F::PHONE, dirty);
    sync_eq(appearance, &src.appearance, F::APPEARANCE, dirty);
    sync_copy(web_ui_available, src.web_ui_available, F::WEB_UI_AVAILABLE, dirty);
    sync_copy(real_ip_enabled, src.real_ip_enabled, F::REAL_IP_ENABLED, dirty);
    sync_eq(real_ip, &src.real_ip, F::REAL_IP, dirty);
    sync_copy(web_ui_enabled, src.web_ui_enabled, F::WEB_UI_ENABLED, dirty);
    sync_eq(web_ui_port, &src.web_ui_port, F::WEB_UI_PORT, dirty);
    sync_copy(web_ui_running, src.web_ui_running, F::WEB_UI_RUNNING, dirty);
    sync_eq(web_ui_local_url, &src.web_ui_local_url, F::WEB_UI_LOCAL_URL, dirty);
    sync_eq(web_ui_lan_url, &src.web_ui_lan_url, F::WEB_UI_LAN_URL, dirty);
    sync_eq(web_ui_qr, &src.web_ui_qr, F::WEB_UI_QR, dirty);
    sync_copy(web_ui_can_open, src.web_ui_can_open, F::WEB_UI_CAN_OPEN, dirty);
    sync_eq(web_ui_error, &src.web_ui_error, F::WEB_UI_ERROR, dirty);
    sync_eq(notice, &src.notice, F::NOTICE, dirty);
    sync_copy(notice_key, src.notice_key, F::NOTICE_KEY, dirty);
    sync_copy(has_notice, src.has_notice, F::HAS_NOTICE, dirty);
    sync_eq(error, &src.error, F::ERROR, dirty);
    sync_copy(error_key, src.error_key, F::ERROR_KEY, dirty);
    sync_copy(has_error, src.has_error, F::HAS_ERROR, dirty);
    sync_copy(folder_refused, src.folder_refused, F::FOLDER_REFUSED, dirty);
    sync_copy(folder_refused_key, src.folder_refused_key, F::FOLDER_REFUSED_KEY, dirty);
    sync_copy(play_next_count, src.play_next_count, F::PLAY_NEXT_COUNT, dirty);
    sync_copy(mini_window_supported, src.mini_window_supported, F::MINI_WINDOW_SUPPORTED, dirty);
    sync_copy(mini_window, src.mini_window, F::MINI_WINDOW, dirty);
    sync_copy(mini_window_blur, src.mini_window_blur, F::MINI_WINDOW_BLUR, dirty);
    sync_copy(mini_window_snap, src.mini_window_snap, F::MINI_WINDOW_SNAP, dirty);
    sync_eq(mini_window_theme, &src.mini_window_theme, F::MINI_WINDOW_THEME, dirty);
    sync_eq(
        mini_window_lyric_effect,
        &src.mini_window_lyric_effect,
        F::MINI_WINDOW_LYRIC_EFFECT,
        dirty,
    );
    sync_copy(mini_volume_open, src.mini_volume_open, F::MINI_VOLUME_OPEN, dirty);
    sync_copy(mini_playlist_open, src.mini_playlist_open, F::MINI_PLAYLIST_OPEN, dirty);
    sync_copy(
        mini_playlist_scroll_tick,
        src.mini_playlist_scroll_tick,
        F::MINI_PLAYLIST_SCROLL_TICK,
        dirty,
    );
    sync_f64(mini_height, src.mini_height, F::MINI_HEIGHT, dirty);
    sync_eq(mini_backdrop, &src.mini_backdrop, F::MINI_BACKDROP, dirty);
    sync_eq(mini_appearance, &src.mini_appearance, F::MINI_APPEARANCE, dirty);
    sync_eq(mini_lyric_effect_name, &src.mini_lyric_effect_name, F::MINI_LYRIC_EFFECT_NAME, dirty);
    sync_f64(mini_lyric_size, src.mini_lyric_size, F::MINI_LYRIC_SIZE, dirty);
    sync_f64(mini_lyric_opacity, src.mini_lyric_opacity, F::MINI_LYRIC_OPACITY, dirty);
    sync_eq(mini_lyric_text, &src.mini_lyric_text, F::MINI_LYRIC_TEXT, dirty);
    sync_f64(
        mini_lyric_duration,
        src.mini_lyric_duration,
        F::MINI_LYRIC_DURATION,
        dirty,
    );
    sync_eq(mini_lyric_key, &src.mini_lyric_key, F::MINI_LYRIC_KEY, dirty);
    sync_copy(mini_has_queue, src.mini_has_queue, F::MINI_HAS_QUEUE, dirty);
    sync_eq(ui_font, &src.ui_font, F::UI_FONT, dirty);
    sync_eq(lyric_font, &src.lyric_font, F::LYRIC_FONT, dirty);
    sync_eq(track_font, &src.track_font, F::TRACK_FONT, dirty);
    sync_copy(fonts_available, src.fonts_available, F::FONTS_AVAILABLE, dirty);
    sync_copy(has_custom_fonts, src.has_custom_fonts, F::HAS_CUSTOM_FONTS, dirty);
    sync_eq(keys, &src.keys, F::KEYS, dirty);
    sync_eq(default_keys, &src.default_keys, F::DEFAULT_KEYS, dirty);
    sync_copy(keys_changed, src.keys_changed, F::KEYS_CHANGED, dirty);
    sync_copy(
        global_shortcuts_supported,
        src.global_shortcuts_supported,
        F::GLOBAL_SHORTCUTS_SUPPORTED,
        dirty,
    );
    sync_copy(
        global_shortcuts_enabled,
        src.global_shortcuts_enabled,
        F::GLOBAL_SHORTCUTS_ENABLED,
        dirty,
    );
    sync_eq(global_keys, &src.global_keys, F::GLOBAL_KEYS, dirty);
    sync_eq(
        default_global_keys,
        &src.default_global_keys,
        F::DEFAULT_GLOBAL_KEYS,
        dirty,
    );
    sync_copy(
        global_keys_changed,
        src.global_keys_changed,
        F::GLOBAL_KEYS_CHANGED,
        dirty,
    );
    sync_eq(
        shortcut_notice,
        &src.shortcut_notice,
        F::SHORTCUT_NOTICE,
        dirty,
    );
    sync_copy(
        shortcut_notice_key,
        src.shortcut_notice_key,
        F::SHORTCUT_NOTICE_KEY,
        dirty,
    );

    if !check_vecs {
        return;
    }

    // Heavy `Vec` collections: only clone and mark dirty when contents changed.
    sync_eq(accounts, &src.accounts, F::ACCOUNTS, dirty);
    sync_eq(mine, &src.mine, F::MINE, dirty);
    sync_eq(created, &src.created, F::CREATED, dirty);
    sync_eq(collected, &src.collected, F::COLLECTED, dirty);
    sync_eq(
        collected_albums,
        &src.collected_albums,
        F::COLLECTED_ALBUMS,
        dirty,
    );
    sync_eq(
        local_playlists,
        &src.local_playlists,
        F::LOCAL_PLAYLISTS,
        dirty,
    );
    sync_eq(
        artist_picker_items,
        &src.artist_picker_items,
        F::ARTIST_PICKER_ITEMS,
        dirty,
    );
    sync_eq(album_songs, &src.album_songs, F::ALBUM_SONGS, dirty);
    sync_eq(album_comments, &src.album_comments, F::ALBUM_COMMENTS, dirty);
    sync_eq(artist_songs, &src.artist_songs, F::ARTIST_SONGS, dirty);
    sync_eq(artist_albums, &src.artist_albums, F::ARTIST_ALBUMS, dirty);
    sync_eq(
        user_created_playlists,
        &src.user_created_playlists,
        F::USER_CREATED_PLAYLISTS,
        dirty,
    );
    sync_eq(
        user_subscribed_playlists,
        &src.user_subscribed_playlists,
        F::USER_SUBSCRIBED_PLAYLISTS,
        dirty,
    );
    sync_eq(user_top_songs, &src.user_top_songs, F::USER_TOP_SONGS, dirty);
    sync_eq(opened_songs, &src.opened_songs, F::OPENED_SONGS, dirty);
    sync_eq(local, &src.local, F::LOCAL, dirty);
    sync_eq(folders, &src.folders, F::FOLDERS, dirty);
    sync_eq(match_candidates, &src.match_candidates, F::MATCH_CANDIDATES, dirty);
    sync_eq(history, &src.history, F::HISTORY, dirty);
    sync_eq(queue, &src.queue, F::QUEUE, dirty);
    sync_eq(listen_years, &src.listen_years, F::LISTEN_YEARS, dirty);
    sync_eq(top_songs, &src.top_songs, F::TOP_SONGS, dirty);
    sync_eq(medals, &src.medals, F::MEDALS, dirty);
    sync_eq(plugins, &src.plugins, F::PLUGINS, dirty);
    sync_eq(offers, &src.offers, F::OFFERS, dirty);
    sync_eq(downloads, &src.downloads, F::DOWNLOADS, dirty);
    sync_eq(lyrics, &src.lyrics, F::LYRICS, dirty);
    sync_eq(lyrics_near, &src.lyrics_near, F::LYRICS_NEAR, dirty);
    sync_eq(comments, &src.comments, F::COMMENTS, dirty);
    sync_eq(together_users, &src.together_users, F::TOGETHER_USERS, dirty);
    sync_eq(mini_queue, &src.mini_queue, F::MINI_QUEUE, dirty);
    sync_eq(font_options, &src.font_options, F::FONT_OPTIONS, dirty);
    sync_eq(custom_fonts, &src.custom_fonts, F::CUSTOM_FONTS, dirty);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bern::media::MediaSource;
    use enji_protocol::enji::{LyricLine, Song};

    fn dummy_song(id: i64) -> Song {
        Song {
            id,
            index: 0,
            rank: 1,
            name: format!("Song {id}"),
            artists: "Artist".into(),
            artist_list: Vec::new(),
            album: "Album".into(),
            cover: MediaSource::new(""),
            artwork: MediaSource::new(""),
            seconds: 180.0,
            duration: "3:00".into(),
            unavailable: false,
            vip: false,
            album_id: 0,
            artist_id: 0,
            file: String::new(),
            plays: 0,
            added: 0,
            place: 0,
            downloaded: false,
        }
    }

    fn dummy_line(key: i64, text: &str) -> LyricLine {
        LyricLine {
            key,
            time: key as f64 * 3.0,
            text: text.into(),
            translation: String::new(),
            translated: false,
            current: false,
            word_path: String::new(),
            ruby: String::new(),
            blur: 3.5,
        }
    }

    #[test]
    fn lyrics_line_sync_updates_flags_in_place_without_reallocating_vecs() {
        let mut base = crate::net::initial_state();
        base.local = vec![dummy_song(1), dummy_song(2)];
        base.opened_songs = vec![dummy_song(3)];
        base.lyrics = vec![dummy_line(0, "Line 0"), dummy_line(1, "Line 1"), dummy_line(2, "Line 2")];

        let mut dst = base.clone();
        let local_ptr = dst.local.as_ptr();
        let opened_ptr = dst.opened_songs.as_ptr();
        let lyric0_text_ptr = dst.lyrics[0].text.as_ptr();

        let mut shared = SharedState::new(base);
        shared.dirty = 0;
        shared.state.line = 1;
        shared.state.lyrics[1].current = true;
        shared.state.lyrics[1].blur = 0.0;
        shared.state.lyrics[0].blur = 1.2;
        shared.state.scroll_to = 1;
        shared.state.scroll_tick = 5;
        shared.state.lyric_now = "Line 1".into();
        shared.mark(DIRTY_LYRICS_LINE);

        let mut dirty = Vec::new();
        assert!(shared.sync_into(&mut dst, &mut dirty));
        assert_eq!(shared.dirty_mask(), 0);
        assert_eq!(dst.line, 1);
        assert!(dst.lyrics[1].current);
        assert_eq!(dst.lyrics[1].blur, 0.0);
        assert_eq!(dst.lyrics[0].blur, 1.2);
        assert_eq!(dst.scroll_tick, 5);
        assert_eq!(dst.lyric_now, "Line 1");
        // Untouched Vecs and lyric text buffers were never reallocated or cloned.
        assert_eq!(dst.local.as_ptr(), local_ptr);
        assert_eq!(dst.opened_songs.as_ptr(), opened_ptr);
        assert_eq!(dst.lyrics[0].text.as_ptr(), lyric0_text_ptr);
        // Dirty field indices report only the changed lyric fields, never heavy song lists.
        for expected in [F::LINE, F::SCROLL_TO, F::SCROLL_TICK, F::LYRIC_NOW, F::LYRICS] {
            assert!(dirty.contains(&expected), "missing dirty field {expected}");
        }
        for unexpected in [F::LOCAL, F::OPENED_SONGS, F::QUEUE, F::VOLUME, F::BROWSING] {
            assert!(!dirty.contains(&unexpected), "unexpected dirty field {unexpected}");
        }
    }

    #[test]
    fn scalar_sync_skips_heavy_vecs_and_auto_sync_only_clones_changed_vecs() {
        let mut base = crate::net::initial_state();
        base.local = vec![dummy_song(10), dummy_song(20)];
        base.queue = vec![dummy_song(30)];

        let mut dst = base.clone();
        let local_ptr = dst.local.as_ptr();
        let queue_ptr = dst.queue.as_ptr();

        let mut shared = SharedState::new(base);
        shared.dirty = 0;
        shared.state.volume = 42.0;
        shared.mark(DIRTY_SCALARS);
        let mut dirty = Vec::new();
        assert!(shared.sync_into(&mut dst, &mut dirty));
        assert_eq!(dst.volume, 42.0);
        assert_eq!(dirty, vec![F::VOLUME]);
        assert_eq!(dst.local.as_ptr(), local_ptr);
        assert_eq!(dst.queue.as_ptr(), queue_ptr);

        // Now modify only `queue` with DIRTY_AUTO: `local` must NOT be cloned or marked dirty.
        dirty.clear();
        shared.state.queue.push(dummy_song(40));
        shared.mark(DIRTY_AUTO);
        assert!(shared.sync_into(&mut dst, &mut dirty));
        assert_eq!(dst.queue.len(), 2);
        assert_eq!(dirty, vec![F::QUEUE]);
        assert_eq!(dst.local.as_ptr(), local_ptr);

        // No-op sync with DIRTY_AUTO produces empty dirty list and returns false.
        dirty.clear();
        shared.mark(DIRTY_AUTO);
        assert!(!shared.sync_into(&mut dst, &mut dirty));
        assert!(dirty.is_empty());
    }
}
