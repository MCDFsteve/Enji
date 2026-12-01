#![cfg_attr(not(target_os = "windows"), allow(dead_code))]
//! Pure-Rust layout, hit-testing, theme tokens, scroll math, and desktop-lyric
//! typography mapping for the Enji Mini player window.
//!
//! Kept free of Win32 imports so all geometry and interaction invariants are
//! unit-tested on every target platform.

use enji_protocol::enji::{DesktopLyricEffect, DesktopLyricStyle};

/// Logical dimensions (96-DPI DIPs) for the Enji-styled Mini window.
pub const DEFAULT_WIDTH: f32 = 388.0;
pub const MIN_WIDTH: f32 = 304.0;
pub const MAX_WIDTH: f32 = 640.0;

pub const MAIN_BAR_HEIGHT: f32 = 48.0;
pub const TOP_LYRIC_HEIGHT: f32 = 28.0;
pub const BOTTOM_INFO_HEIGHT: f32 = 26.0;
pub const STRIP_GAP: f32 = 3.0;
pub const VOLUME_STRIP_HEIGHT: f32 = 34.0;

pub const PLAYLIST_ROW_HEIGHT: f32 = 30.0;
pub const PLAYLIST_VISIBLE_ROWS: usize = 10;
pub const PLAYLIST_HEIGHT: f32 = PLAYLIST_ROW_HEIGHT * PLAYLIST_VISIBLE_ROWS as f32;

pub const COVER_SIZE: f32 = 38.0;
pub const COVER_MARGIN: f32 = 5.0;
pub const COVER_RADIUS: f32 = 6.0;

pub const RESIZE_BORDER_PX: f32 = 5.0;
pub const SCROLLBAR_WIDTH: f32 = 6.0;
pub const SCROLLBAR_MARGIN: f32 = 3.0;
pub const MIN_SCROLLBAR_THUMB: f32 = 22.0;

/// Enji brand accent ("臙脂" #FF0732).
pub const ENJI_ACCENT_RGB: (f32, f32, f32) = (1.0, 7.0 / 255.0, 50.0 / 255.0);

/// Simple axis-aligned logical rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self { left, top, right, bottom }
    }

    pub const fn from_xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { left: x, top: y, right: x + w, bottom: y + h }
    }

    pub const fn width(&self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub const fn height(&self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub const fn center_x(&self) -> f32 {
        (self.left + self.right) * 0.5
    }

    pub const fn center_y(&self) -> f32 {
        (self.top + self.bottom) * 0.5
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// Interactive state flags that determine which panels are expanded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelState {
    pub hovered: bool,
    pub playlist_open: bool,
    pub volume_open: bool,
}

impl PanelState {
    /// Whether the top pull-out live lyric bar is visible.
    pub const fn shows_top_lyric(self) -> bool {
        self.hovered
    }

    /// Whether the center of the main bar shows transport controls instead of inline lyrics.
    pub const fn shows_transport(self) -> bool {
        self.hovered
    }

    /// Whether the bottom pull-out `<Song> - <Artist>` info strip is visible.
    pub const fn shows_bottom_info(self) -> bool {
        self.hovered && !self.playlist_open && !self.volume_open
    }
}

/// Smooth animation progress (`0.0..=1.0`) for the hover pull-out strips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnimState {
    /// Progress of the top pull-out live lyric bar (`0.0` hidden .. `1.0` open).
    pub top_lyric: f32,
    /// Progress of the bottom pull-out `<Song> - <Artist>` strip (`0.0` hidden .. `1.0` open).
    pub bottom_info: f32,
}

impl AnimState {
    pub fn targets(panels: PanelState) -> (f32, f32) {
        (
            if panels.shows_top_lyric() { 1.0 } else { 0.0 },
            if panels.shows_bottom_info() { 1.0 } else { 0.0 },
        )
    }

    /// Advance animation linearly by `dt_secs` toward targets over `duration_secs`.
    /// Returns `true` if any value changed.
    pub fn step(&mut self, panels: PanelState, dt_secs: f32, duration_secs: f32) -> bool {
        let (target_top, target_bottom) = Self::targets(panels);
        let delta = if duration_secs > 0.0 {
            (dt_secs / duration_secs).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mut changed = false;

        let next_top = move_toward(self.top_lyric, target_top, delta);
        if (next_top - self.top_lyric).abs() > 0.0001 {
            self.top_lyric = next_top;
            changed = true;
        }

        // Never animate bottom info while playlist or volume panel is open.
        let next_bottom = if panels.playlist_open || panels.volume_open {
            0.0
        } else {
            move_toward(self.bottom_info, target_bottom, delta)
        };
        if (next_bottom - self.bottom_info).abs() > 0.0001 {
            self.bottom_info = next_bottom;
            changed = true;
        }

        changed
    }

    pub fn is_settled(&self, panels: PanelState) -> bool {
        let (target_top, target_bottom) = Self::targets(panels);
        (self.top_lyric - target_top).abs() <= 0.001
            && (self.bottom_info - target_bottom).abs() <= 0.001
    }
}

#[inline]
fn move_toward(current: f32, target: f32, max_delta: f32) -> f32 {
    if (target - current).abs() <= max_delta {
        target
    } else if target > current {
        current + max_delta
    } else {
        current - max_delta
    }
}

/// Smooth cubic ease-out curve (`0.0..=1.0`).
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

/// Full computed logical geometry of the core Mini window (`main_hwnd`).
///
/// The top pull-out lyric strip and bottom pull-out song info strip live in
/// separate fixed-size layered popup windows so `main_hwnd` NEVER resizes or
/// shifts Y on mouse hover — completely eliminating icon twitching and DWM
/// Acrylic resize lag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiniLayout {
    pub width: f32,
    pub total_height: f32,
    /// Always `0.0` for `main_hwnd`.
    pub main_bar_y: f32,

    pub main_bar_rect: RectF,
    pub cover_rect: RectF,
    pub center_rect: RectF,

    pub prev_btn: RectF,
    pub play_btn: RectF,
    pub next_btn: RectF,

    pub like_btn: RectF,
    pub volume_btn: RectF,
    pub playlist_btn: RectF,
    pub close_btn: RectF,
    pub restore_btn: RectF,

    pub volume_strip_rect: Option<RectF>,
    pub volume_mute_btn: Option<RectF>,
    pub volume_track_rect: Option<RectF>,
    pub playlist_rect: Option<RectF>,
}

/// Hit-test target under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitZone {
    ResizeLeft,
    ResizeRight,
    Prev,
    PlayPause,
    Next,
    Like,
    VolumeToggle,
    PlaylistToggle,
    Close,
    Restore,
    VolumeMute,
    VolumeSlider,
    PlaylistScrollbar,
    PlaylistRow(usize),
    DragBar,
    None,
}

impl MiniLayout {
    /// Compute the exact logical layout of `main_hwnd` for a given width and expansion state.
    /// Invariant: `main_bar_y` is always `0.0` and `total_height` does not change on hover.
    pub fn compute(width: f32, panels: PanelState) -> Self {
        let width = width.clamp(MIN_WIDTH, MAX_WIDTH);

        let main_bar_y = 0.0;
        let main_bar_rect = RectF::from_xywh(0.0, main_bar_y, width, MAIN_BAR_HEIGHT);

        let cover_rect = RectF::from_xywh(
            COVER_MARGIN,
            main_bar_y + (MAIN_BAR_HEIGHT - COVER_SIZE) * 0.5,
            COVER_SIZE,
            COVER_SIZE,
        );

        // Right-anchored fixed action cluster:
        // [Like 24] 4 [Volume 24] 4 [Playlist 24] 6 [Close/Restore col 18] 6
        let win_ctrl_w = 18.0;
        let win_ctrl_x = width - 6.0 - win_ctrl_w;
        let close_btn = RectF::from_xywh(win_ctrl_x, main_bar_y + 5.0, win_ctrl_w, 17.0);
        let restore_btn = RectF::from_xywh(win_ctrl_x, main_bar_y + 25.0, win_ctrl_w, 17.0);

        let btn_w = 24.0;
        let btn_h = 26.0;
        let btn_y = main_bar_y + (MAIN_BAR_HEIGHT - btn_h) * 0.5;

        let playlist_x = win_ctrl_x - 6.0 - btn_w;
        let volume_x = playlist_x - 4.0 - btn_w;
        let like_x = volume_x - 4.0 - btn_w;

        let like_btn = RectF::from_xywh(like_x, btn_y, btn_w, btn_h);
        let volume_btn = RectF::from_xywh(volume_x, btn_y, btn_w, btn_h);
        let playlist_btn = RectF::from_xywh(playlist_x, btn_y, btn_w, btn_h);

        let center_left = cover_rect.right + 10.0;
        let center_right = (like_btn.left - 8.0).max(center_left + 40.0);
        let center_rect = RectF::new(center_left, main_bar_y, center_right, main_bar_y + MAIN_BAR_HEIGHT);

        // Centered transport controls inside `center_rect`:
        // [Prev 24] 10 [Play 30] 10 [Next 24]
        let cx = center_rect.center_x();
        let cy = center_rect.center_y();
        let play_d = 30.0;
        let step_w = 24.0;
        let step_h = 26.0;
        let gap = 10.0;

        let play_btn = RectF::from_xywh(cx - play_d * 0.5, cy - play_d * 0.5, play_d, play_d);
        let prev_btn = RectF::from_xywh(play_btn.left - gap - step_w, cy - step_h * 0.5, step_w, step_h);
        let next_btn = RectF::from_xywh(play_btn.right + gap, cy - step_h * 0.5, step_w, step_h);

        let mut cursor_y = main_bar_rect.bottom;

        let (volume_strip_rect, volume_mute_btn, volume_track_rect) = if panels.volume_open {
            let strip = RectF::from_xywh(0.0, cursor_y, width, VOLUME_STRIP_HEIGHT);
            cursor_y = strip.bottom;
            let mute = RectF::from_xywh(12.0, strip.top + 4.0, 26.0, strip.height() - 8.0);
            // Leave 42px on the right for the percentage label ("100%").
            let track = RectF::new(mute.right + 8.0, strip.top + 6.0, (width - 48.0).max(mute.right + 40.0), strip.bottom - 6.0);
            (Some(strip), Some(mute), Some(track))
        } else {
            (None, None, None)
        };

        let playlist_rect = if panels.playlist_open {
            let r = RectF::from_xywh(0.0, cursor_y, width, PLAYLIST_HEIGHT);
            cursor_y = r.bottom;
            Some(r)
        } else {
            None
        };

        Self {
            width,
            total_height: cursor_y,
            main_bar_y,
            main_bar_rect,
            cover_rect,
            center_rect,
            prev_btn,
            play_btn,
            next_btn,
            like_btn,
            volume_btn,
            playlist_btn,
            close_btn,
            restore_btn,
            volume_strip_rect,
            volume_mute_btn,
            volume_track_rect,
            playlist_rect,
        }
    }

    /// Hit-test a logical client-area coordinate `(x, y)`.
    pub fn hit_test(
        &self,
        x: f32,
        y: f32,
        panels: PanelState,
        track_count: usize,
        scroll_offset: f32,
    ) -> HitZone {
        if x < 0.0 || y < 0.0 || x >= self.width || y >= self.total_height {
            return HitZone::None;
        }

        // Left / right edge horizontal resize zones.
        if x <= RESIZE_BORDER_PX {
            return HitZone::ResizeLeft;
        }
        if x >= self.width - RESIZE_BORDER_PX {
            return HitZone::ResizeRight;
        }

        if self.close_btn.contains(x, y) {
            return HitZone::Close;
        }
        if self.restore_btn.contains(x, y) {
            return HitZone::Restore;
        }
        if self.like_btn.contains(x, y) {
            return HitZone::Like;
        }
        if self.volume_btn.contains(x, y) {
            return HitZone::VolumeToggle;
        }
        if self.playlist_btn.contains(x, y) {
            return HitZone::PlaylistToggle;
        }

        if panels.shows_transport() {
            if self.prev_btn.contains(x, y) {
                return HitZone::Prev;
            }
            if self.play_btn.contains(x, y) {
                return HitZone::PlayPause;
            }
            if self.next_btn.contains(x, y) {
                return HitZone::Next;
            }
        }

        if let Some(mute) = self.volume_mute_btn {
            if mute.contains(x, y) {
                return HitZone::VolumeMute;
            }
        }
        if let Some(track) = self.volume_track_rect {
            if track.contains(x, y) {
                return HitZone::VolumeSlider;
            }
        }

        if let Some(pl) = self.playlist_rect {
            if pl.contains(x, y) {
                if let Some(sb) = self.scrollbar_track_rect(track_count) {
                    if x >= sb.left - 3.0 {
                        return HitZone::PlaylistScrollbar;
                    }
                }
                let local_y = y - pl.top + scroll_offset;
                if local_y >= 0.0 {
                    let row = (local_y / PLAYLIST_ROW_HEIGHT).floor() as usize;
                    if row < track_count {
                        return HitZone::PlaylistRow(row);
                    }
                }
                return HitZone::None;
            }
        }

        if self.main_bar_rect.contains(x, y) {
            return HitZone::DragBar;
        }

        HitZone::None
    }

    /// Maximum scrollable pixel offset for `track_count` playlist rows.
    pub fn max_scroll(&self, track_count: usize) -> f32 {
        let content_h = track_count as f32 * PLAYLIST_ROW_HEIGHT;
        let view_h = self.playlist_rect.map_or(PLAYLIST_HEIGHT, |r| r.height());
        (content_h - view_h).max(0.0)
    }

    /// Scrollbar track rect if the playlist overflows its visible viewport.
    pub fn scrollbar_track_rect(&self, track_count: usize) -> Option<RectF> {
        let pl = self.playlist_rect?;
        if self.max_scroll(track_count) <= 0.5 {
            return None;
        }
        Some(RectF::new(
            pl.right - SCROLLBAR_MARGIN - SCROLLBAR_WIDTH,
            pl.top + 4.0,
            pl.right - SCROLLBAR_MARGIN,
            pl.bottom - 4.0,
        ))
    }

    /// Scrollbar pill thumb rect for current scroll offset.
    pub fn scrollbar_thumb_rect(&self, track_count: usize, scroll_offset: f32) -> Option<RectF> {
        let track = self.scrollbar_track_rect(track_count)?;
        let content_h = (track_count as f32 * PLAYLIST_ROW_HEIGHT).max(1.0);
        let view_h = self.playlist_rect?.height();
        let max_s = (content_h - view_h).max(1.0);
        let ratio = (scroll_offset / max_s).clamp(0.0, 1.0);
        let thumb_h = ((view_h / content_h) * track.height())
            .clamp(MIN_SCROLLBAR_THUMB, track.height());
        let travel = (track.height() - thumb_h).max(0.0);
        let top = track.top + ratio * travel;
        Some(RectF::new(track.left, top, track.right, top + thumb_h))
    }

    /// Convert a pointer X coordinate over the volume track into a volume percentage `0.0..=100.0`.
    pub fn volume_from_x(&self, x: f32) -> Option<f64> {
        let track = self.volume_track_rect?;
        let pad = 6.0;
        let span = (track.width() - pad * 2.0).max(1.0);
        let frac = ((x - (track.left + pad)) / span).clamp(0.0, 1.0);
        Some((frac as f64 * 100.0).round())
    }
}

/// Compute physical HWND `(left, top, width, height)` keeping the core main bar
/// anchored at `anchor_bar_y` while clamping safely inside the monitor work area.
pub fn anchored_window_rect(
    anchor_x: i32,
    anchor_bar_y: i32,
    layout: &MiniLayout,
    scale: f32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32, i32, i32) {
    let w = (layout.width * scale).round().max(1.0) as i32;
    let h = (layout.total_height * scale).round().max(1.0) as i32;
    let top_offset = (layout.main_bar_y * scale).round() as i32;

    let mut x = anchor_x;
    let mut y = anchor_bar_y - top_offset;

    if work_right > work_left {
        let max_x = (work_right - w).max(work_left);
        x = x.clamp(work_left, max_x);
    }
    if work_bottom > work_top {
        let max_y = (work_bottom - h).max(work_top);
        y = y.clamp(work_top, max_y);
    }
    (x, y, w, h)
}

/// Physical screen rect `(x, y, width, height)` for the fixed-size top pull-out
/// lyric strip sitting directly above `main_hwnd`. Returns `None` if there is
/// no room above the window (e.g. docked flush to the very top of the screen).
pub fn top_strip_screen_rect(
    main_x: i32,
    main_y: i32,
    main_w: i32,
    scale: f32,
    work_top: i32,
) -> Option<(i32, i32, i32, i32)> {
    let h = (TOP_LYRIC_HEIGHT * scale).round().max(1.0) as i32;
    let gap = (STRIP_GAP * scale).round() as i32;
    let y = main_y - gap - h;
    if y < work_top {
        // Still show flush at `work_top` if at least half fits above `main_y`.
        let avail = main_y - work_top - 1;
        if avail < h / 2 {
            return None;
        }
        return Some((main_x, work_top, main_w.max(1), avail.min(h)));
    }
    Some((main_x, y, main_w.max(1), h))
}

/// Physical screen rect `(x, y, width, height)` for the fixed-size bottom
/// pull-out `<Song> - <Artist>` strip sitting directly below `main_hwnd`.
pub fn bottom_strip_screen_rect(
    main_x: i32,
    main_bottom: i32,
    main_w: i32,
    scale: f32,
    work_bottom: i32,
) -> Option<(i32, i32, i32, i32)> {
    let h = (BOTTOM_INFO_HEIGHT * scale).round().max(1.0) as i32;
    let gap = (STRIP_GAP * scale).round() as i32;
    let y = main_bottom + gap;
    if y + h > work_bottom {
        let avail = work_bottom - y;
        if avail < h / 2 {
            return None;
        }
        return Some((main_x, y, main_w.max(1), avail));
    }
    Some((main_x, y, main_w.max(1), h))
}

/// Scroll offset that keeps `active_index` comfortably visible inside the playlist viewport.
pub fn scroll_to_reveal(active_index: usize, track_count: usize, current_scroll: f32) -> f32 {
    if track_count == 0 || active_index >= track_count {
        return 0.0;
    }
    let max_scroll = (track_count as f32 * PLAYLIST_ROW_HEIGHT - PLAYLIST_HEIGHT).max(0.0);
    let row_top = active_index as f32 * PLAYLIST_ROW_HEIGHT;
    let row_bottom = row_top + PLAYLIST_ROW_HEIGHT;
    if row_top >= current_scroll && row_bottom <= current_scroll + PLAYLIST_HEIGHT {
        return current_scroll.clamp(0.0, max_scroll);
    }
    // Place active track roughly a third down the viewport.
    let target = row_top - PLAYLIST_ROW_HEIGHT * 3.0;
    target.clamp(0.0, max_scroll)
}

/// Resolved RGBA color `[r, g, b, a]` in `0.0..=1.0`.
pub type Rgba = [f32; 4];

/// Resolved Enji-styled palette for the Mini window (Dark/Light × Glass/Solid).
#[derive(Clone, Copy, Debug)]
pub struct MiniPalette {
    pub dark: bool,
    pub blur: bool,
    pub main_bg: Rgba,
    pub strip_bg: Rgba,
    /// Semi-opaque frosted tint used by the layered top/bottom pull-out strip windows.
    pub floating_strip_bg: Rgba,
    pub drawer_odd_bg: Rgba,
    pub drawer_even_bg: Rgba,
    pub drawer_hover_bg: Rgba,
    pub drawer_active_bg: Rgba,
    pub border: Rgba,
    pub divider: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub icon_primary: Rgba,
    pub icon_secondary: Rgba,
    pub icon_win_ctrl: Rgba,
    pub btn_hover_bg: Rgba,
    pub close_hover_bg: Rgba,
    pub play_ring: Rgba,
    pub accent: Rgba,
    pub scrollbar_thumb: Rgba,
    pub slider_track: Rgba,
}

impl MiniPalette {
    pub fn resolve(dark: bool, blur: bool) -> Self {
        let accent = [ENJI_ACCENT_RGB.0, ENJI_ACCENT_RGB.1, ENJI_ACCENT_RGB.2, 1.0];
        if dark {
            let a_main = if blur { 0.62 } else { 1.0 };
            let a_strip = if blur { 0.54 } else { 1.0 };
            let a_odd = if blur { 0.56 } else { 1.0 };
            let a_even = if blur { 0.48 } else { 1.0 };
            Self {
                dark: true,
                blur,
                main_bg: [0.135, 0.145, 0.172, a_main],
                strip_bg: [0.175, 0.188, 0.220, a_strip],
                floating_strip_bg: [0.155, 0.168, 0.198, if blur { 0.88 } else { 0.98 }],
                drawer_odd_bg: [0.145, 0.155, 0.182, a_odd],
                drawer_even_bg: [0.125, 0.135, 0.160, a_even],
                drawer_hover_bg: [1.0, 1.0, 1.0, 0.08],
                drawer_active_bg: [1.0, 0.03, 0.20, if blur { 0.20 } else { 0.16 }],
                border: [1.0, 1.0, 1.0, 0.13],
                divider: [1.0, 1.0, 1.0, 0.08],
                text_primary: [0.97, 0.97, 0.99, 1.0],
                text_secondary: [0.70, 0.72, 0.76, 1.0],
                text_muted: [0.54, 0.56, 0.60, 1.0],
                icon_primary: [0.98, 0.98, 1.0, 1.0],
                icon_secondary: [0.68, 0.70, 0.74, 1.0],
                icon_win_ctrl: [0.52, 0.54, 0.58, 1.0],
                btn_hover_bg: [1.0, 1.0, 1.0, 0.11],
                close_hover_bg: [0.85, 0.14, 0.22, 0.85],
                play_ring: [1.0, 1.0, 1.0, 0.45],
                accent,
                scrollbar_thumb: [1.0, 1.0, 1.0, 0.24],
                slider_track: [1.0, 1.0, 1.0, 0.18],
            }
        } else {
            let a_main = if blur { 0.72 } else { 1.0 };
            let a_strip = if blur { 0.64 } else { 1.0 };
            let a_odd = if blur { 0.68 } else { 1.0 };
            let a_even = if blur { 0.58 } else { 1.0 };
            Self {
                dark: false,
                blur,
                main_bg: [0.965, 0.968, 0.978, a_main],
                strip_bg: [0.935, 0.940, 0.955, a_strip],
                floating_strip_bg: [0.955, 0.960, 0.972, if blur { 0.90 } else { 0.98 }],
                drawer_odd_bg: [0.975, 0.978, 0.985, a_odd],
                drawer_even_bg: [0.948, 0.952, 0.965, a_even],
                drawer_hover_bg: [0.0, 0.0, 0.0, 0.055],
                drawer_active_bg: [1.0, 0.03, 0.20, 0.11],
                border: [0.0, 0.0, 0.0, 0.11],
                divider: [0.0, 0.0, 0.0, 0.07],
                text_primary: [0.11, 0.12, 0.15, 1.0],
                text_secondary: [0.38, 0.40, 0.46, 1.0],
                text_muted: [0.52, 0.54, 0.60, 1.0],
                icon_primary: [0.12, 0.13, 0.16, 1.0],
                icon_secondary: [0.36, 0.38, 0.44, 1.0],
                icon_win_ctrl: [0.46, 0.48, 0.54, 1.0],
                btn_hover_bg: [0.0, 0.0, 0.0, 0.07],
                close_hover_bg: [0.88, 0.14, 0.22, 0.90],
                play_ring: [0.0, 0.0, 0.0, 0.28],
                accent,
                scrollbar_thumb: [0.0, 0.0, 0.0, 0.22],
                slider_track: [0.0, 0.0, 0.0, 0.14],
            }
        }
    }
}

/// Resolved lyric typography derived from Enji's `DesktopLyricStyle` settings,
/// scaled cleanly into the compact Mini window bar & top pull-out strip.
///
/// Foreground color is fixed to crisp theme-adaptive white (dark mode) or deep
/// charcoal black (light mode), with dark shadow/outline in dark mode and a
/// frosted white glow/emboss halo in light mode so black text never turns muddy.
#[derive(Clone, Debug, PartialEq)]
pub struct MiniLyricStyle {
    pub font_size: f32,
    pub color: Rgba,
    pub effect: DesktopLyricEffect,
    pub effect_color: Rgba,
    pub effect_alpha: f32,
}

impl MiniLyricStyle {
    pub fn from_settings(
        style: &DesktopLyricStyle,
        effect: &DesktopLyricEffect,
        dark: bool,
    ) -> Self {
        // Map desktop primary_size (10..72, default 30) smoothly to 11.5..15.5 DIPs.
        let t = ((style.primary_size.clamp(10.0, 72.0) - 10.0) / 62.0) as f32;
        let font_size = 11.5 + t * 4.0;

        let opacity = (style.opacity.clamp(35.0, 100.0) / 100.0) as f32;

        let (color, effect_rgb, effect_alpha) = if dark {
            let ea = match effect {
                DesktopLyricEffect::None => 0.0,
                DesktopLyricEffect::Shadow => 0.42 * opacity,
                DesktopLyricEffect::Outline => 0.56 * opacity,
            };
            ([0.97, 0.98, 1.0, opacity], [0.0, 0.0, 0.0], ea)
        } else {
            // Light mode: crisp deep charcoal black text paired with a subtle
            // frosted white emboss/halo so CJK strokes stay razor-sharp.
            let ea = match effect {
                DesktopLyricEffect::None => 0.0,
                DesktopLyricEffect::Shadow => 0.56 * opacity,
                DesktopLyricEffect::Outline => 0.64 * opacity,
            };
            ([0.09, 0.10, 0.13, opacity], [1.0, 1.0, 1.0], ea)
        };

        Self {
            font_size,
            color,
            effect: effect.clone(),
            effect_color: [effect_rgb[0], effect_rgb[1], effect_rgb[2], effect_alpha],
            effect_alpha,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_window_height_never_changes_on_hover() {
        let idle = MiniLayout::compute(DEFAULT_WIDTH, PanelState::default());
        assert_eq!(idle.total_height, MAIN_BAR_HEIGHT);
        assert_eq!(idle.main_bar_y, 0.0);
        assert!(idle.playlist_rect.is_none());

        // Hovering does NOT change main_hwnd height or main_bar_y (strips are separate popups).
        let hover = MiniLayout::compute(
            DEFAULT_WIDTH,
            PanelState { hovered: true, playlist_open: false, volume_open: false },
        );
        assert_eq!(hover.main_bar_y, 0.0);
        assert_eq!(hover.total_height, MAIN_BAR_HEIGHT);

        let playlist = MiniLayout::compute(
            DEFAULT_WIDTH,
            PanelState { hovered: false, playlist_open: true, volume_open: false },
        );
        assert_eq!(playlist.main_bar_y, 0.0);
        assert_eq!(playlist.total_height, MAIN_BAR_HEIGHT + PLAYLIST_HEIGHT);
        assert!(playlist.playlist_rect.is_some());

        let playlist_hover = MiniLayout::compute(
            DEFAULT_WIDTH,
            PanelState { hovered: true, playlist_open: true, volume_open: false },
        );
        assert_eq!(playlist_hover.main_bar_y, 0.0);
        assert_eq!(playlist_hover.total_height, MAIN_BAR_HEIGHT + PLAYLIST_HEIGHT);
    }

    #[test]
    fn floating_strip_rects_sit_above_and_below_main_window() {
        let top = top_strip_screen_rect(500, 300, 388, 1.0, 0).unwrap();
        assert_eq!(top, (500, 300 - STRIP_GAP as i32 - TOP_LYRIC_HEIGHT as i32, 388, TOP_LYRIC_HEIGHT as i32));
        // Near top edge of screen: returns None when no room.
        assert!(top_strip_screen_rect(500, 5, 388, 1.0, 0).is_none());

        let bottom = bottom_strip_screen_rect(500, 348, 388, 1.0, 1040).unwrap();
        assert_eq!(bottom, (500, 348 + STRIP_GAP as i32, 388, BOTTOM_INFO_HEIGHT as i32));
        // Docked flush to the bottom of the work area: returns None instead of overlapping taskbar.
        assert!(bottom_strip_screen_rect(500, 1040, 388, 1.0, 1040).is_none());
    }

    #[test]
    fn hit_testing_and_playlist_scrolling_behave_accurately() {
        let panels = PanelState { hovered: true, playlist_open: true, volume_open: false };
        let layout = MiniLayout::compute(DEFAULT_WIDTH, panels);
        assert_eq!(
            layout.hit_test(layout.play_btn.center_x(), layout.play_btn.center_y(), panels, 20, 0.0),
            HitZone::PlayPause
        );
        assert_eq!(
            layout.hit_test(layout.close_btn.center_x(), layout.close_btn.center_y(), panels, 20, 0.0),
            HitZone::Close
        );
        assert_eq!(
            layout.hit_test(layout.restore_btn.center_x(), layout.restore_btn.center_y(), panels, 20, 0.0),
            HitZone::Restore
        );
        let pl = layout.playlist_rect.unwrap();
        assert_eq!(
            layout.hit_test(60.0, pl.top + PLAYLIST_ROW_HEIGHT * 2.5, panels, 20, 0.0),
            HitZone::PlaylistRow(2)
        );
        assert_eq!(scroll_to_reveal(0, 20, 0.0), 0.0);
        assert!(scroll_to_reveal(15, 20, 0.0) > 0.0);
    }

    #[test]
    fn desktop_style_maps_to_compact_mini_lyric_typography() {
        let style = DesktopLyricStyle {
            primary_size: 30.0,
            secondary_size: 18.0,
            primary_rgb: 0x00ff88,
            secondary_rgb: 0xffffff,
            opacity: 80.0,
            effect: DesktopLyricEffect::Outline,
        };
        let dark_resolved = MiniLyricStyle::from_settings(&style, &DesktopLyricEffect::Outline, true);
        assert!(dark_resolved.font_size >= 11.5 && dark_resolved.font_size <= 15.5);
        assert!(dark_resolved.color[0] > 0.9 && dark_resolved.color[1] > 0.9);
        assert!((dark_resolved.color[3] - 0.8).abs() < 0.01);
        assert_eq!(dark_resolved.effect_color[0], 0.0);

        let light_resolved = MiniLyricStyle::from_settings(&style, &DesktopLyricEffect::Outline, false);
        assert!(light_resolved.color[0] < 0.15 && light_resolved.color[1] < 0.15);
        assert_eq!(light_resolved.effect_color[0], 1.0);
        assert!(light_resolved.effect_alpha > 0.4);

        let none_resolved = MiniLyricStyle::from_settings(&style, &DesktopLyricEffect::None, false);
        assert_eq!(none_resolved.effect_alpha, 0.0);
    }

    #[test]
    fn animation_steps_smoothly_and_suppresses_bottom_info_when_playlist_open() {
        let hover = PanelState { hovered: true, playlist_open: false, volume_open: false };
        let mut anim = AnimState::default();
        assert!(anim.step(hover, 0.075, 0.15));
        assert!((anim.top_lyric - 0.5).abs() < 0.01);
        assert!((anim.bottom_info - 0.5).abs() < 0.01);

        let with_playlist = PanelState { hovered: true, playlist_open: true, volume_open: false };
        anim.step(with_playlist, 0.016, 0.15);
        assert_eq!(anim.bottom_info, 0.0);
    }
}
