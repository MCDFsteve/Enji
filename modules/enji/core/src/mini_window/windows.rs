//! Native Windows Win32 host thread, 3-HWND frameless Acrylic/Solid DWM main
//! window + lightweight layered floating hover strips, smooth pull-out
//! animation, native OS dragging, and mouse/DPI/theme event handling for the
//! Enji Mini player window.

use std::{
    cell::RefCell,
    ffi::c_void,
    mem::{size_of, size_of_val},
    path::PathBuf,
    sync::{Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use enji_protocol::enji::Appearance;
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
                DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL,
                DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
            },
            Gdi::{
                BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
                MONITORINFO, MonitorFromPoint, PAINTSTRUCT, ScreenToClient, ValidateRect,
            },
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        },
        UI::{
            Controls::MARGINS,
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetThreadDpiAwarenessContext,
            },
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            WindowsAndMessaging::{
                CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
                DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetWindowRect,
                HTCAPTION, HTCLIENT, HWND_MESSAGE, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_SIZEWE,
                KillTimer, LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
                SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOMOVE, SWP_NOSIZE,
                SWP_SHOWWINDOW, SendMessageW, SetCursor, SetTimer, SetWindowPos, ShowWindow,
                TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CAPTURECHANGED,
                WM_CLOSE, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE,
                WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN,
                WM_PAINT, WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSEXW, WS_CLIPCHILDREN,
                WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::{BOOL, s, w},
};

use super::{
    MiniAction, MiniPlacement, MiniSnapshot,
    layout::{
        AnimState, DEFAULT_WIDTH, HitZone, MAIN_BAR_HEIGHT, MAX_WIDTH, MIN_WIDTH, MiniLayout,
        PLAYLIST_ROW_HEIGHT, PanelState, anchored_window_rect, bottom_strip_screen_rect,
        scroll_to_reveal, top_strip_screen_rect,
    },
    render::{DecodedCover, RenderState, Renderer, decode_rounded_cover},
};

const WM_APP_WAKE: u32 = WM_APP + 1;
const WM_APP_COVER_READY: u32 = WM_APP + 2;
/// `WM_MOUSELEAVE` numeric constant (0x02A3), kept local to avoid Win32 metadata
/// module splits between `UI::Controls` and `UI::WindowsAndMessaging`.
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

const TIMER_LEAVE_ID: usize = 1;
const TIMER_ANIM_ID: usize = 2;
const LEAVE_DEBOUNCE_MS: u32 = 140;
const ANIM_FRAME_MS: u32 = 16;
const ANIM_DURATION_SECS: f32 = 0.16;
const RESIZE_THROTTLE_MS: u64 = 16;
const DRAG_THRESHOLD_PX: i32 = 4;

type CoverResult = (u64, Option<PathBuf>, Option<DecodedCover>);

enum HostMsg {
    WarmUp,
    Show(MiniSnapshot),
    Hide,
    Shutdown,
}

enum MoveOutcome {
    None,
    Emit(MiniAction),
    StartNativeMove,
}

struct Channel {
    tx: mpsc::Sender<HostMsg>,
    wake_hwnd: isize,
}

static CHANNEL: OnceLock<Mutex<Option<Channel>>> = OnceLock::new();

fn channel_cell() -> &'static Mutex<Option<Channel>> {
    CHANNEL.get_or_init(|| Mutex::new(None))
}

thread_local! {
    static HOST: RefCell<Option<HostState>> = const { RefCell::new(None) };
}

fn ensure_thread_and_send(msg: HostMsg) {
    let Ok(mut guard) = channel_cell().lock() else {
        return;
    };

    let msg = if let Some(ch) = guard.as_ref() {
        match ch.tx.send(msg) {
            Ok(()) => {
                post_wake(ch.wake_hwnd);
                return;
            }
            Err(mpsc::SendError(returned)) => {
                *guard = None;
                returned
            }
        }
    } else {
        msg
    };

    if let Some(ch) = spawn_host_thread() {
        let wake_hwnd = ch.wake_hwnd;
        let _ = ch.tx.send(msg);
        *guard = Some(ch);
        post_wake(wake_hwnd);
    }
}

/// Pre-warm the background Win32 thread, hidden HWND, DWM frame, and Direct2D /
/// DirectWrite factories so the very first Mini window open is instantaneous.
pub fn warm_up() {
    ensure_thread_and_send(HostMsg::WarmUp);
}

/// Show or update the native Mini window with the latest snapshot.
pub fn show(snapshot: MiniSnapshot) {
    ensure_thread_and_send(HostMsg::Show(snapshot));
}

/// Hide the native Mini window while keeping its host thread ready.
pub fn hide() {
    let Ok(guard) = channel_cell().lock() else {
        return;
    };
    if let Some(ch) = guard.as_ref() {
        if ch.tx.send(HostMsg::Hide).is_ok() {
            post_wake(ch.wake_hwnd);
        }
    }
}

/// Shut down the Mini window and its dedicated Win32 thread cleanly.
pub fn shutdown() {
    let ch = channel_cell().lock().ok().and_then(|mut g| g.take());
    if let Some(ch) = ch {
        let _ = ch.tx.send(HostMsg::Shutdown);
        post_wake(ch.wake_hwnd);
    }
}

fn post_wake(wake_hwnd_raw: isize) {
    if wake_hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(wake_hwnd_raw as *mut c_void);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0));
    }
}

fn spawn_host_thread() -> Option<Channel> {
    let (tx, rx) = mpsc::channel::<HostMsg>();
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<isize>>(1);

    let spawned = thread::Builder::new()
        .name("enji-mini-window".to_string())
        .spawn(move || run_host_thread(rx, ready_tx));

    if spawned.is_err() {
        return None;
    }

    let wake_hwnd = ready_rx.recv().ok().flatten()?;
    Some(Channel { tx, wake_hwnd })
}

fn run_host_thread(rx: mpsc::Receiver<HostMsg>, ready_tx: mpsc::SyncSender<Option<isize>>) {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let com_initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };

    let Ok(hmodule) = (unsafe { GetModuleHandleW(None) }) else {
        let _ = ready_tx.send(None);
        if com_initialized {
            unsafe { CoUninitialize() };
        }
        return;
    };
    let hinstance: HINSTANCE = hmodule.into();

    register_window_classes(hinstance);

    let wake_hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EnjiMiniWakeClass"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(_) => {
            let _ = ready_tx.send(None);
            if com_initialized {
                unsafe { CoUninitialize() };
            }
            return;
        }
    };

    let wake_hwnd_raw = wake_hwnd.0 as isize;
    HOST.with(|cell| {
        *cell.borrow_mut() = Some(HostState::new(rx, hinstance, wake_hwnd_raw));
    });

    let _ = ready_tx.send(Some(wake_hwnd_raw));

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }

    HOST.with(|cell| {
        if let Some(mut state) = cell.borrow_mut().take() {
            state.teardown();
        }
    });

    unsafe {
        let _ = DestroyWindow(wake_hwnd);
    }
    if com_initialized {
        unsafe { CoUninitialize() };
    }
}

fn register_window_classes(hinstance: HINSTANCE) {
    let default_cursor = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };

    let wake_wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wake_wnd_proc),
        hInstance: hinstance,
        lpszClassName: w!("EnjiMiniWakeClass"),
        ..Default::default()
    };

    let mini_wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(mini_wnd_proc),
        hInstance: hinstance,
        hCursor: default_cursor,
        lpszClassName: w!("EnjiMiniWindowClass"),
        ..Default::default()
    };

    let strip_wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(strip_wnd_proc),
        hInstance: hinstance,
        lpszClassName: w!("EnjiMiniStripClass"),
        ..Default::default()
    };

    unsafe {
        let _ = RegisterClassExW(&wake_wc);
        let _ = RegisterClassExW(&mini_wc);
        let _ = RegisterClassExW(&strip_wc);
    }
}

fn create_strip_window(hinstance: HINSTANCE) -> Option<HWND> {
    unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("EnjiMiniStripClass"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinstance),
            None,
        )
    }
    .ok()
}

#[derive(Clone, Copy, Debug)]
enum DragMode {
    None,
    Move {
        start_screen_x: i32,
        start_screen_y: i32,
    },
    ResizeLeft {
        start_screen_x: i32,
        start_right_px: i32,
        start_width: f32,
        moved: bool,
    },
    ResizeRight {
        start_screen_x: i32,
        start_width: f32,
        moved: bool,
    },
    Volume,
    Scrollbar {
        grab_offset_y: f32,
    },
}

struct HostState {
    rx: mpsc::Receiver<HostMsg>,
    hinstance: HINSTANCE,
    wake_hwnd_raw: isize,
    hwnd: Option<HWND>,
    top_strip_hwnd: Option<HWND>,
    bottom_strip_hwnd: Option<HWND>,
    top_strip_visible: bool,
    bottom_strip_visible: bool,
    visible: bool,
    renderer: Option<Renderer>,

    cover_tx: mpsc::Sender<CoverResult>,
    cover_rx: mpsc::Receiver<CoverResult>,
    cover_path_requested: Option<PathBuf>,
    cover_gen: u64,

    snapshot: Option<MiniSnapshot>,
    panels: PanelState,
    anim: AnimState,
    layout: MiniLayout,
    hot: HitZone,
    pressed_zone: HitZone,
    scroll_offset: f32,

    anchor_x: i32,
    anchor_bar_y: i32,
    logical_width: f32,
    placement_initialized: bool,
    scale: f32,
    last_rect: Option<(i32, i32, i32, i32)>,

    dark: bool,
    blur: bool,
    backdrop_applied: bool,
    win10_acrylic_active: bool,
    win10_acrylic_downgraded: bool,

    tracking_mouse: bool,
    leave_timer_active: bool,
    anim_timer_active: bool,
    last_anim_tick: Instant,
    drag: DragMode,
    native_moving: bool,
    in_size_move: bool,
    last_resize_at: Option<Instant>,
}

impl HostState {
    fn new(rx: mpsc::Receiver<HostMsg>, hinstance: HINSTANCE, wake_hwnd_raw: isize) -> Self {
        let panels = PanelState::default();
        let anim = AnimState::default();
        let (cover_tx, cover_rx) = mpsc::channel();
        Self {
            rx,
            hinstance,
            wake_hwnd_raw,
            hwnd: None,
            top_strip_hwnd: None,
            bottom_strip_hwnd: None,
            top_strip_visible: false,
            bottom_strip_visible: false,
            visible: false,
            renderer: None,
            cover_tx,
            cover_rx,
            cover_path_requested: None,
            cover_gen: 0,
            snapshot: None,
            panels,
            anim,
            layout: MiniLayout::compute(DEFAULT_WIDTH, panels),
            hot: HitZone::None,
            pressed_zone: HitZone::None,
            scroll_offset: 0.0,
            anchor_x: 0,
            anchor_bar_y: 0,
            logical_width: DEFAULT_WIDTH,
            placement_initialized: false,
            scale: 1.0,
            last_rect: None,
            dark: true,
            blur: true,
            backdrop_applied: false,
            win10_acrylic_active: false,
            win10_acrylic_downgraded: false,
            tracking_mouse: false,
            leave_timer_active: false,
            anim_timer_active: false,
            last_anim_tick: Instant::now(),
            drag: DragMode::None,
            native_moving: false,
            in_size_move: false,
            last_resize_at: None,
        }
    }

    fn hide_top_strip(&mut self) {
        if self.top_strip_visible {
            if let Some(strip_hwnd) = self.top_strip_hwnd {
                unsafe {
                    let _ = ShowWindow(strip_hwnd, SW_HIDE);
                }
            }
            self.top_strip_visible = false;
        }
    }

    fn hide_bottom_strip(&mut self) {
        if self.bottom_strip_visible {
            if let Some(strip_hwnd) = self.bottom_strip_hwnd {
                unsafe {
                    let _ = ShowWindow(strip_hwnd, SW_HIDE);
                }
            }
            self.bottom_strip_visible = false;
        }
    }

    fn hide_strips(&mut self) {
        self.hide_top_strip();
        self.hide_bottom_strip();
    }

    fn teardown(&mut self) {
        self.cancel_leave_timer();
        self.stop_anim_timer();
        self.hide_strips();
        if !matches!(self.drag, DragMode::None) {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.drag = DragMode::None;
        }
        if let Some(hwnd) = self.hwnd {
            self.restore_win10_acrylic(hwnd);
        }
        self.native_moving = false;
        self.in_size_move = false;
        self.last_resize_at = None;
        self.anim = AnimState::default();
        self.cover_path_requested = None;
        self.cover_gen = self.cover_gen.wrapping_add(1);
        self.renderer = None;
        if let Some(strip_hwnd) = self.top_strip_hwnd.take() {
            unsafe {
                let _ = DestroyWindow(strip_hwnd);
            }
        }
        if let Some(strip_hwnd) = self.bottom_strip_hwnd.take() {
            unsafe {
                let _ = DestroyWindow(strip_hwnd);
            }
        }
        if let Some(hwnd) = self.hwnd.take() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        self.top_strip_visible = false;
        self.bottom_strip_visible = false;
        self.visible = false;
        self.last_rect = None;
    }

    fn handle_wake(&mut self) {
        let mut latest_show: Option<MiniSnapshot> = None;
        let mut want_warmup = false;
        let mut want_hide = false;
        let mut want_shutdown = false;

        loop {
            match self.rx.try_recv() {
                Ok(HostMsg::WarmUp) => {
                    want_warmup = true;
                }
                Ok(HostMsg::Show(snap)) => {
                    latest_show = Some(snap);
                    want_hide = false;
                }
                Ok(HostMsg::Hide) => {
                    latest_show = None;
                    want_hide = true;
                }
                Ok(HostMsg::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => {
                    want_shutdown = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }

        if want_shutdown {
            self.teardown();
            unsafe { PostQuitMessage(0) };
            return;
        }

        if want_hide {
            self.apply_hide();
            return;
        }

        if let Some(snap) = latest_show {
            self.apply_show(snap);
            return;
        }

        if want_warmup {
            self.apply_warm_up();
        }
    }

    fn handle_cover_ready(&mut self) {
        let mut updated = false;
        while let Ok((generation, path, decoded)) = self.cover_rx.try_recv() {
            if generation == self.cover_gen {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.set_decoded_cover(path, decoded);
                    updated = true;
                }
            }
        }
        if updated && self.visible {
            if let Some(hwnd) = self.hwnd {
                self.paint_now(hwnd);
            }
        }
    }

    fn apply_warm_up(&mut self) {
        let _ = self.ensure_window();
    }

    fn ensure_window(&mut self) -> Option<HWND> {
        if let Some(hwnd) = self.hwnd {
            return Some(hwnd);
        }

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                w!("EnjiMiniWindowClass"),
                w!("Enji Mini"),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(self.hinstance),
                None,
            )
        }
        .ok()?;

        self.top_strip_hwnd = create_strip_window(self.hinstance);
        self.bottom_strip_hwnd = create_strip_window(self.hinstance);
        self.top_strip_visible = false;
        self.bottom_strip_visible = false;

        self.hwnd = Some(hwnd);
        self.scale = window_scale(hwnd);
        if self.renderer.is_none() {
            self.renderer = Renderer::new().ok();
        }
        prewarm_dwm_frame(hwnd);
        self.backdrop_applied = false;
        self.win10_acrylic_active = false;
        self.win10_acrylic_downgraded = false;
        self.last_rect = None;
        Some(hwnd)
    }

    fn request_cover_async(&mut self, cover_path: Option<PathBuf>) {
        if cover_path == self.cover_path_requested {
            return;
        }

        self.cover_gen = self.cover_gen.wrapping_add(1);
        self.cover_path_requested = cover_path.clone();

        match cover_path {
            None => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.set_decoded_cover(None, None);
                }
            }
            Some(path) => {
                let generation = self.cover_gen;
                let tx = self.cover_tx.clone();
                let wake_raw = self.wake_hwnd_raw;
                let _ = thread::Builder::new()
                    .name("enji-mini-cover".to_string())
                    .spawn(move || {
                        let decoded = decode_rounded_cover(&path);
                        if tx.send((generation, Some(path), decoded)).is_ok() && wake_raw != 0 {
                            let wake_hwnd = HWND(wake_raw as *mut c_void);
                            unsafe {
                                let _ = PostMessageW(
                                    Some(wake_hwnd),
                                    WM_APP_COVER_READY,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                    });
            }
        }
    }

    fn apply_show(&mut self, snap: MiniSnapshot) {
        let Some(hwnd) = self.ensure_window() else {
            return;
        };

        let dark = resolve_dark(&snap.appearance);
        let blur = snap.blur;

        if !self.placement_initialized {
            if let Some(p) = snap.placement {
                self.logical_width = (p.width as f32).clamp(MIN_WIDTH, MAX_WIDTH);
                self.anchor_x = p.x;
                self.anchor_bar_y = p.y;
            } else {
                self.logical_width = DEFAULT_WIDTH;
                let work = monitor_work_area(POINT { x: 0, y: 0 });
                let w_px = (self.logical_width * self.scale).round() as i32;
                self.anchor_x = work.right - w_px - 32;
                self.anchor_bar_y = work.top + 64;
            }
            self.placement_initialized = true;
        }

        if dark != self.dark || blur != self.blur || !self.backdrop_applied {
            self.dark = dark;
            self.blur = blur;
            self.win10_acrylic_downgraded = false;
            self.win10_acrylic_active = apply_backdrop(hwnd, self.dark, self.blur);
            self.backdrop_applied = true;
        }

        self.request_cover_async(snap.cover_path.clone());

        let track_count = snap.queue.len();
        self.snapshot = Some(snap);
        self.layout = MiniLayout::compute(self.logical_width, self.panels);
        self.scroll_offset = self
            .scroll_offset
            .clamp(0.0, self.layout.max_scroll(track_count));

        if !self.visible {
            let _ = self.sync_geometry_only();
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            self.visible = true;
            let new_scale = window_scale(hwnd);
            if (new_scale - self.scale).abs() > 0.001 {
                self.scale = new_scale;
                self.last_rect = None;
                let _ = self.sync_geometry_only();
            }
            self.paint_now(hwnd);
        } else {
            self.sync_geometry_and_paint(hwnd);
            if self.top_strip_visible || self.bottom_strip_visible {
                self.update_strips();
            }
        }
    }

    fn apply_hide(&mut self) {
        self.cancel_leave_timer();
        self.stop_anim_timer();
        self.hide_strips();
        if !matches!(self.drag, DragMode::None) {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.drag = DragMode::None;
        }
        if let Some(hwnd) = self.hwnd {
            self.restore_win10_acrylic(hwnd);
        }
        self.native_moving = false;
        self.in_size_move = false;
        self.last_resize_at = None;
        self.panels.hovered = false;
        self.anim = AnimState::default();
        self.hot = HitZone::None;
        self.pressed_zone = HitZone::None;
        self.tracking_mouse = false;
        self.layout = MiniLayout::compute(self.logical_width, self.panels);
        self.last_rect = None;

        if let Some(hwnd) = self.hwnd {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        self.visible = false;
    }

    fn sync_geometry_only(&mut self) -> bool {
        let Some(hwnd) = self.hwnd else {
            return false;
        };
        self.layout = MiniLayout::compute(self.logical_width, self.panels);
        if let Some(snap) = &self.snapshot {
            self.scroll_offset = self
                .scroll_offset
                .clamp(0.0, self.layout.max_scroll(snap.queue.len()));
        }

        if self.in_size_move {
            return false;
        }

        let probe_x = self.anchor_x + (self.layout.width * self.scale * 0.5).round() as i32;
        let probe_y = self.anchor_bar_y + (MAIN_BAR_HEIGHT * self.scale * 0.5).round() as i32;
        let work = monitor_work_area(POINT {
            x: probe_x,
            y: probe_y,
        });

        let rect = anchored_window_rect(
            self.anchor_x,
            self.anchor_bar_y,
            &self.layout,
            self.scale,
            work.left,
            work.top,
            work.right,
            work.bottom,
        );

        if self.last_rect != Some(rect) {
            self.last_rect = Some(rect);
            let (x, y, w, h) = rect;
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_NOCOPYBITS,
                );
            }
            true
        } else {
            false
        }
    }

    fn sync_geometry(&mut self) {
        if self.sync_geometry_only() && self.visible {
            if let Some(hwnd) = self.hwnd {
                self.paint_now(hwnd);
            }
        }
    }

    fn sync_geometry_and_paint(&mut self, hwnd: HWND) {
        let _ = self.sync_geometry_only();
        if self.visible {
            self.paint_now(hwnd);
        }
    }

    fn invalidate(&self) {
        if let Some(hwnd) = self.hwnd {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }

    fn render_frame(&mut self, hwnd: HWND) {
        let mut rc = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut rc) };
        let width_px = (rc.right - rc.left).max(1) as u32;
        let height_px = (rc.bottom - rc.top).max(1) as u32;

        if let (Some(renderer), Some(snapshot)) = (self.renderer.as_mut(), self.snapshot.as_ref()) {
            let state = RenderState {
                snapshot,
                layout: &self.layout,
                panels: self.panels,
                hot: self.hot,
                dark: self.dark,
                scale: self.scale,
                scroll_offset: self.scroll_offset,
            };
            if renderer.paint(hwnd, width_px, height_px, &state).is_err() {
                renderer.reset_target();
                let _ = renderer.paint(hwnd, width_px, height_px, &state);
            }
        }
    }

    fn paint_now(&mut self, hwnd: HWND) {
        if !self.visible {
            return;
        }
        self.render_frame(hwnd);
        unsafe {
            let _ = ValidateRect(Some(hwnd), None);
        }
    }

    fn update_strips(&mut self) {
        if !self.visible
            || self.in_size_move
            || self.native_moving
            || matches!(
                self.drag,
                DragMode::ResizeLeft { .. } | DragMode::ResizeRight { .. }
            )
        {
            self.hide_strips();
            return;
        }

        let Some(hwnd) = self.hwnd else {
            self.hide_strips();
            return;
        };
        let Some(rc) = window_rect(hwnd) else {
            self.hide_strips();
            return;
        };
        let main_x = rc.left;
        let main_y = rc.top;
        let main_w = (rc.right - rc.left).max(1);
        let main_bottom = rc.bottom;

        let probe_x = main_x + main_w / 2;
        let probe_y = main_y + (MAIN_BAR_HEIGHT * self.scale * 0.5).round() as i32;
        let work = monitor_work_area(POINT {
            x: probe_x,
            y: probe_y,
        });

        // Top floating live lyric strip.
        let top_target = if self.anim.top_lyric > 0.005 {
            top_strip_screen_rect(main_x, main_y, main_w, self.scale, work.top)
        } else {
            None
        };
        if let (Some((sx, sy, sw, sh)), Some(strip_hwnd)) = (top_target, self.top_strip_hwnd) {
            let painted = if let (Some(renderer), Some(snapshot)) =
                (self.renderer.as_mut(), self.snapshot.as_ref())
            {
                renderer
                    .paint_top_strip(
                        strip_hwnd,
                        (sx, sy),
                        sw,
                        sh,
                        self.anim.top_lyric,
                        snapshot,
                        self.dark,
                        self.scale,
                    )
                    .is_ok()
            } else {
                false
            };
            if painted {
                if !self.top_strip_visible {
                    unsafe {
                        let _ = SetWindowPos(
                            strip_hwnd,
                            Some(HWND_TOPMOST),
                            sx,
                            sy,
                            sw,
                            sh,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                        );
                    }
                    self.top_strip_visible = true;
                }
            } else {
                self.hide_top_strip();
            }
        } else {
            self.hide_top_strip();
        }

        // Bottom floating `<Song> - <Artist>` strip (strictly hidden while playlist or volume panel is open).
        let bottom_target = if !self.panels.playlist_open
            && !self.panels.volume_open
            && self.anim.bottom_info > 0.005
        {
            bottom_strip_screen_rect(main_x, main_bottom, main_w, self.scale, work.bottom)
        } else {
            None
        };
        if let (Some((sx, sy, sw, sh)), Some(strip_hwnd)) = (bottom_target, self.bottom_strip_hwnd)
        {
            let painted = if let (Some(renderer), Some(snapshot)) =
                (self.renderer.as_mut(), self.snapshot.as_ref())
            {
                renderer
                    .paint_bottom_strip(
                        strip_hwnd,
                        (sx, sy),
                        sw,
                        sh,
                        self.anim.bottom_info,
                        snapshot,
                        self.dark,
                        self.scale,
                    )
                    .is_ok()
            } else {
                false
            };
            if painted {
                if !self.bottom_strip_visible {
                    unsafe {
                        let _ = SetWindowPos(
                            strip_hwnd,
                            Some(HWND_TOPMOST),
                            sx,
                            sy,
                            sw,
                            sh,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                        );
                    }
                    self.bottom_strip_visible = true;
                }
            } else {
                self.hide_bottom_strip();
            }
        } else {
            self.hide_bottom_strip();
        }
    }

    fn downgrade_win10_acrylic(&mut self, hwnd: HWND) {
        if self.win10_acrylic_active && self.blur && !self.win10_acrylic_downgraded {
            apply_win10_accent(hwnd, ACCENT_ENABLE_BLURBEHIND);
            self.win10_acrylic_downgraded = true;
        }
    }

    fn restore_win10_acrylic(&mut self, hwnd: HWND) {
        if self.win10_acrylic_downgraded {
            self.win10_acrylic_downgraded = false;
            if self.win10_acrylic_active && self.blur {
                apply_win10_accent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND);
            }
        }
    }

    fn track_count(&self) -> usize {
        self.snapshot.as_ref().map_or(0, |s| s.queue.len())
    }

    fn arm_mouse_leave(&mut self, hwnd: HWND) {
        if self.tracking_mouse {
            return;
        }
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
            self.tracking_mouse = true;
        }
    }

    fn start_leave_timer(&mut self, hwnd: HWND) {
        let timer = unsafe { SetTimer(Some(hwnd), TIMER_LEAVE_ID, LEAVE_DEBOUNCE_MS, None) };
        if timer != 0 {
            self.leave_timer_active = true;
        }
    }

    fn cancel_leave_timer(&mut self) {
        if self.leave_timer_active {
            if let Some(hwnd) = self.hwnd {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_LEAVE_ID);
                }
            }
            self.leave_timer_active = false;
        }
    }

    fn ensure_anim_running(&mut self, hwnd: HWND) {
        if !self.anim.is_settled(self.panels) {
            if !self.anim_timer_active {
                let timer = unsafe { SetTimer(Some(hwnd), TIMER_ANIM_ID, ANIM_FRAME_MS, None) };
                if timer != 0 {
                    self.anim_timer_active = true;
                    self.last_anim_tick = Instant::now();
                }
            }
        } else {
            self.stop_anim_timer();
        }
    }

    fn stop_anim_timer(&mut self) {
        if self.anim_timer_active {
            if let Some(hwnd) = self.hwnd {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_ANIM_ID);
                }
            }
            self.anim_timer_active = false;
        }
    }

    fn client_logical_from_cursor(&self, hwnd: HWND, fallback: (f32, f32)) -> (f32, f32) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok()
            && unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool()
        {
            (pt.x as f32 / self.scale, pt.y as f32 / self.scale)
        } else {
            fallback
        }
    }

    fn update_scrollbar_from_y(&mut self, ly: f32, grab_offset_y: f32) {
        let track_count = self.track_count();
        let Some(track) = self.layout.scrollbar_track_rect(track_count) else {
            return;
        };
        let Some(thumb) = self
            .layout
            .scrollbar_thumb_rect(track_count, self.scroll_offset)
        else {
            return;
        };
        let travel = (track.height() - thumb.height()).max(1.0);
        let ratio = ((ly - grab_offset_y - track.top) / travel).clamp(0.0, 1.0);
        let next = ratio * self.layout.max_scroll(track_count);
        if (next - self.scroll_offset).abs() > 0.01 {
            self.scroll_offset = next;
            self.invalidate();
        }
    }

    fn apply_volume_at_x(&mut self, lx: f32) -> Option<MiniAction> {
        let vol = self.layout.volume_from_x(lx)?;
        let changed = self
            .snapshot
            .as_ref()
            .is_none_or(|s| (s.volume - vol).abs() > 0.01);
        if changed {
            if let Some(snap) = self.snapshot.as_mut() {
                snap.volume = vol;
            }
            self.invalidate();
            Some(MiniAction::SetVolume(vol))
        } else {
            None
        }
    }

    fn compute_resize_left(
        &self,
        cursor_x: i32,
        start_screen_x: i32,
        start_right_px: i32,
        start_width: f32,
    ) -> (f32, i32) {
        let probe_y = self.anchor_bar_y + (MAIN_BAR_HEIGHT * self.scale * 0.5).round() as i32;
        let work = monitor_work_area(POINT {
            x: start_right_px - 1,
            y: probe_y,
        });
        let max_width_from_left = ((start_right_px - work.left) as f32 / self.scale).max(MIN_WIDTH);
        let effective_max_width = MAX_WIDTH.min(max_width_from_left);
        let dx_px = cursor_x - start_screen_x;
        let new_width =
            (start_width - dx_px as f32 / self.scale).clamp(MIN_WIDTH, effective_max_width);
        let new_w_px = (new_width * self.scale).round() as i32;
        let new_anchor_x = (start_right_px - new_w_px).max(work.left);
        (new_width, new_anchor_x)
    }

    fn handle_paint(&mut self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let _hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        self.render_frame(hwnd);
        unsafe {
            let _ = EndPaint(hwnd, &ps);
        }
    }

    fn handle_mouse_move(&mut self, hwnd: HWND, lparam: LPARAM) -> MoveOutcome {
        let lx = get_x_lparam(lparam) as f32 / self.scale;
        let ly = get_y_lparam(lparam) as f32 / self.scale;

        self.cancel_leave_timer();
        self.arm_mouse_leave(hwnd);

        let mut need_sync_paint = false;
        let mut need_repaint = false;
        if !self.panels.hovered {
            self.panels.hovered = true;
            self.anim.step(self.panels, 0.016, ANIM_DURATION_SECS);
            self.last_anim_tick = Instant::now();
            self.ensure_anim_running(hwnd);
            self.update_strips();
            need_sync_paint = true;
        }

        match self.drag {
            DragMode::Move {
                start_screen_x,
                start_screen_y,
            } => {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    let dx = pt.x - start_screen_x;
                    let dy = pt.y - start_screen_y;
                    if dx.abs() >= DRAG_THRESHOLD_PX || dy.abs() >= DRAG_THRESHOLD_PX {
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                        self.drag = DragMode::None;
                        self.native_moving = true;
                        self.tracking_mouse = false;
                        self.hide_strips();
                        self.downgrade_win10_acrylic(hwnd);
                        if need_sync_paint {
                            self.paint_now(hwnd);
                        }
                        return MoveOutcome::StartNativeMove;
                    }
                }
                if need_sync_paint {
                    self.paint_now(hwnd);
                }
                return MoveOutcome::None;
            }
            DragMode::ResizeLeft {
                start_screen_x,
                start_right_px,
                start_width,
                mut moved,
            } => {
                let throttled = self
                    .last_resize_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(RESIZE_THROTTLE_MS));
                if !throttled {
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                        let (new_width, new_anchor_x) = self.compute_resize_left(
                            pt.x,
                            start_screen_x,
                            start_right_px,
                            start_width,
                        );
                        if (new_width - self.logical_width).abs() > 0.01
                            || new_anchor_x != self.anchor_x
                        {
                            self.logical_width = new_width;
                            self.anchor_x = new_anchor_x;
                            moved = true;
                            self.last_resize_at = Some(Instant::now());
                            self.sync_geometry_and_paint(hwnd);
                            need_sync_paint = false;
                        }
                        self.drag = DragMode::ResizeLeft {
                            start_screen_x,
                            start_right_px,
                            start_width,
                            moved,
                        };
                    }
                }
                if need_sync_paint {
                    self.paint_now(hwnd);
                }
                return MoveOutcome::None;
            }
            DragMode::ResizeRight {
                start_screen_x,
                start_width,
                mut moved,
            } => {
                let throttled = self
                    .last_resize_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(RESIZE_THROTTLE_MS));
                if !throttled {
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                        let dx_px = pt.x - start_screen_x;
                        let new_width =
                            (start_width + dx_px as f32 / self.scale).clamp(MIN_WIDTH, MAX_WIDTH);
                        if (new_width - self.logical_width).abs() > 0.01 {
                            self.logical_width = new_width;
                            moved = true;
                            self.last_resize_at = Some(Instant::now());
                            self.sync_geometry_and_paint(hwnd);
                            need_sync_paint = false;
                        }
                        self.drag = DragMode::ResizeRight {
                            start_screen_x,
                            start_width,
                            moved,
                        };
                    }
                }
                if need_sync_paint {
                    self.paint_now(hwnd);
                }
                return MoveOutcome::None;
            }
            DragMode::Volume => {
                if need_sync_paint {
                    self.paint_now(hwnd);
                }
                return match self.apply_volume_at_x(lx) {
                    Some(action) => MoveOutcome::Emit(action),
                    None => MoveOutcome::None,
                };
            }
            DragMode::Scrollbar { grab_offset_y } => {
                if need_sync_paint {
                    self.paint_now(hwnd);
                }
                self.update_scrollbar_from_y(ly, grab_offset_y);
                return MoveOutcome::None;
            }
            DragMode::None => {}
        }

        let new_hot =
            self.layout
                .hit_test(lx, ly, self.panels, self.track_count(), self.scroll_offset);
        if new_hot != self.hot {
            self.hot = new_hot;
            need_repaint = true;
        }

        if need_sync_paint {
            self.paint_now(hwnd);
        } else if need_repaint {
            self.invalidate();
        }
        MoveOutcome::None
    }

    fn handle_mouse_leave(&mut self, hwnd: HWND) {
        self.tracking_mouse = false;
        self.start_leave_timer(hwnd);
    }

    fn handle_leave_timer(&mut self, hwnd: HWND) {
        self.cancel_leave_timer();
        if !matches!(self.drag, DragMode::None) || self.in_size_move {
            return;
        }
        if cursor_inside_window(hwnd) {
            self.arm_mouse_leave(hwnd);
            return;
        }
        if self.panels.hovered || self.hot != HitZone::None {
            self.panels.hovered = false;
            self.hot = HitZone::None;
            if !self.top_strip_visible && !self.bottom_strip_visible {
                // Strips were already hidden (e.g. released drag/resize outside window):
                // snap animation cleanly to 0 without flashing them back onto screen.
                self.anim = AnimState::default();
                self.stop_anim_timer();
            } else {
                self.anim.step(self.panels, 0.016, ANIM_DURATION_SECS);
                self.last_anim_tick = Instant::now();
                self.ensure_anim_running(hwnd);
                self.update_strips();
            }
            self.paint_now(hwnd);
        }
    }

    fn handle_anim_timer(&mut self) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_anim_tick)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_anim_tick = now;

        if !self.visible {
            self.stop_anim_timer();
            self.hide_strips();
            return;
        }

        if self.in_size_move
            || self.native_moving
            || matches!(
                self.drag,
                DragMode::ResizeLeft { .. } | DragMode::ResizeRight { .. }
            )
        {
            return;
        }

        let changed = self.anim.step(self.panels, dt, ANIM_DURATION_SECS);
        if changed {
            self.update_strips();
        }

        if self.anim.is_settled(self.panels) {
            if !changed {
                self.update_strips();
            }
            self.stop_anim_timer();
        }
    }

    fn handle_enter_size_move(&mut self) {
        self.in_size_move = true;
        self.tracking_mouse = false;
        self.cancel_leave_timer();
        self.hide_strips();
    }

    fn handle_exit_size_move(&mut self, hwnd: HWND) -> Option<MiniAction> {
        self.in_size_move = false;
        self.native_moving = false;
        self.restore_win10_acrylic(hwnd);

        let action = if let Some(rc) = window_rect(hwnd) {
            let new_scale = window_scale(hwnd);
            let dpi_changed = (new_scale - self.scale).abs() > 0.001 || self.last_rect.is_none();
            self.scale = new_scale;
            self.anchor_x = rc.left;
            self.anchor_bar_y = rc.top;
            let expected_w = (self.layout.width * self.scale).round().max(1.0) as i32;
            let expected_h = (self.layout.total_height * self.scale).round().max(1.0) as i32;
            if dpi_changed
                || (rc.right - rc.left) != expected_w
                || (rc.bottom - rc.top) != expected_h
            {
                self.last_rect = None;
                self.sync_geometry_and_paint(hwnd);
                if let Some(final_rc) = window_rect(hwnd) {
                    self.anchor_x = final_rc.left;
                    self.anchor_bar_y = final_rc.top;
                }
            } else {
                self.last_rect = Some((rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top));
            }
            Some(MiniAction::PlacementChanged(MiniPlacement {
                x: self.anchor_x,
                y: self.anchor_bar_y,
                width: self.logical_width.round() as i32,
            }))
        } else {
            None
        };

        if cursor_inside_window(hwnd) {
            self.arm_mouse_leave(hwnd);
            self.ensure_anim_running(hwnd);
            self.update_strips();
        } else if self.panels.hovered {
            self.start_leave_timer(hwnd);
        }

        action
    }

    fn finish_native_move_fallback(&mut self, hwnd: HWND) {
        if self.native_moving {
            self.native_moving = false;
            self.in_size_move = false;
            self.restore_win10_acrylic(hwnd);
            if cursor_inside_window(hwnd) {
                self.arm_mouse_leave(hwnd);
                self.ensure_anim_running(hwnd);
                self.update_strips();
            } else if self.panels.hovered {
                self.start_leave_timer(hwnd);
            }
        }
    }

    fn handle_lbutton_down(&mut self, hwnd: HWND, lparam: LPARAM) -> Option<MiniAction> {
        let lx = get_x_lparam(lparam) as f32 / self.scale;
        let ly = get_y_lparam(lparam) as f32 / self.scale;
        let track_count = self.track_count();
        let hit = self
            .layout
            .hit_test(lx, ly, self.panels, track_count, self.scroll_offset);
        self.hot = hit;
        self.pressed_zone = HitZone::None;

        match hit {
            HitZone::None => None,
            HitZone::ResizeLeft => {
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let right_px = window_rect(hwnd).map(|rc| rc.right).unwrap_or_else(|| {
                    self.anchor_x + (self.logical_width * self.scale).round() as i32
                });
                self.drag = DragMode::ResizeLeft {
                    start_screen_x: pt.x,
                    start_right_px: right_px,
                    start_width: self.logical_width,
                    moved: false,
                };
                self.hide_strips();
                self.last_resize_at = None;
                self.downgrade_win10_acrylic(hwnd);
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                None
            }
            HitZone::ResizeRight => {
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                self.drag = DragMode::ResizeRight {
                    start_screen_x: pt.x,
                    start_width: self.logical_width,
                    moved: false,
                };
                self.hide_strips();
                self.last_resize_at = None;
                self.downgrade_win10_acrylic(hwnd);
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                None
            }
            HitZone::DragBar => {
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                self.drag = DragMode::Move {
                    start_screen_x: pt.x,
                    start_screen_y: pt.y,
                };
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                None
            }
            HitZone::VolumeSlider => {
                self.drag = DragMode::Volume;
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                self.apply_volume_at_x(lx)
            }
            HitZone::PlaylistScrollbar => {
                let grab_offset_y = if let Some(thumb) = self
                    .layout
                    .scrollbar_thumb_rect(track_count, self.scroll_offset)
                {
                    if ly >= thumb.top && ly <= thumb.bottom {
                        ly - thumb.top
                    } else {
                        thumb.height() * 0.5
                    }
                } else {
                    0.0
                };
                self.drag = DragMode::Scrollbar { grab_offset_y };
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                self.update_scrollbar_from_y(ly, grab_offset_y);
                None
            }
            clickable => {
                self.pressed_zone = clickable;
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                self.invalidate();
                None
            }
        }
    }

    fn handle_lbutton_up(&mut self, hwnd: HWND, lparam: LPARAM) -> Option<MiniAction> {
        let drag = std::mem::replace(&mut self.drag, DragMode::None);
        let pressed = std::mem::replace(&mut self.pressed_zone, HitZone::None);
        self.last_resize_at = None;
        unsafe {
            let _ = ReleaseCapture();
        }
        self.restore_win10_acrylic(hwnd);

        let mut already_painted = false;
        let action = match drag {
            DragMode::ResizeLeft {
                start_screen_x,
                start_right_px,
                start_width,
                mut moved,
            } => {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    let (new_width, new_anchor_x) =
                        self.compute_resize_left(pt.x, start_screen_x, start_right_px, start_width);
                    if (new_width - self.logical_width).abs() > 0.01
                        || new_anchor_x != self.anchor_x
                    {
                        self.logical_width = new_width;
                        self.anchor_x = new_anchor_x;
                        moved = true;
                        self.sync_geometry_and_paint(hwnd);
                        already_painted = true;
                    }
                }
                if moved {
                    let new_scale = window_scale(hwnd);
                    if (new_scale - self.scale).abs() > 0.001 {
                        self.scale = new_scale;
                        self.last_rect = None;
                        self.sync_geometry_and_paint(hwnd);
                        already_painted = true;
                    }
                    if let Some(rc) = window_rect(hwnd) {
                        self.anchor_x = rc.left;
                        self.anchor_bar_y = rc.top;
                        self.last_rect =
                            Some((rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top));
                    }
                    Some(MiniAction::PlacementChanged(MiniPlacement {
                        x: self.anchor_x,
                        y: self.anchor_bar_y,
                        width: self.logical_width.round() as i32,
                    }))
                } else {
                    None
                }
            }
            DragMode::ResizeRight {
                start_screen_x,
                start_width,
                mut moved,
            } => {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    let dx_px = pt.x - start_screen_x;
                    let new_width =
                        (start_width + dx_px as f32 / self.scale).clamp(MIN_WIDTH, MAX_WIDTH);
                    if (new_width - self.logical_width).abs() > 0.01 {
                        self.logical_width = new_width;
                        moved = true;
                        self.sync_geometry_and_paint(hwnd);
                        already_painted = true;
                    }
                }
                if moved {
                    let new_scale = window_scale(hwnd);
                    if (new_scale - self.scale).abs() > 0.001 {
                        self.scale = new_scale;
                        self.last_rect = None;
                        self.sync_geometry_and_paint(hwnd);
                        already_painted = true;
                    }
                    if let Some(rc) = window_rect(hwnd) {
                        self.anchor_x = rc.left;
                        self.anchor_bar_y = rc.top;
                        self.last_rect =
                            Some((rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top));
                    }
                    Some(MiniAction::PlacementChanged(MiniPlacement {
                        x: self.anchor_x,
                        y: self.anchor_bar_y,
                        width: self.logical_width.round() as i32,
                    }))
                } else {
                    None
                }
            }
            DragMode::Volume | DragMode::Scrollbar { .. } => None,
            DragMode::None | DragMode::Move { .. } => {
                let lx = get_x_lparam(lparam) as f32 / self.scale;
                let ly = get_y_lparam(lparam) as f32 / self.scale;
                let current_hit = self.layout.hit_test(
                    lx,
                    ly,
                    self.panels,
                    self.track_count(),
                    self.scroll_offset,
                );
                self.hot = current_hit;
                if pressed != HitZone::None && pressed == current_hit {
                    if matches!(pressed, HitZone::VolumeToggle | HitZone::PlaylistToggle) {
                        already_painted = true;
                    }
                    self.activate_zone(pressed)
                } else {
                    None
                }
            }
        };

        if matches!(
            drag,
            DragMode::ResizeLeft { .. }
                | DragMode::ResizeRight { .. }
                | DragMode::Volume
                | DragMode::Scrollbar { .. }
        ) {
            let (lx, ly) = self.client_logical_from_cursor(
                hwnd,
                (
                    get_x_lparam(lparam) as f32 / self.scale,
                    get_y_lparam(lparam) as f32 / self.scale,
                ),
            );
            self.hot =
                self.layout
                    .hit_test(lx, ly, self.panels, self.track_count(), self.scroll_offset);
        }

        if cursor_inside_window(hwnd) {
            self.arm_mouse_leave(hwnd);
            if matches!(
                drag,
                DragMode::ResizeLeft { .. } | DragMode::ResizeRight { .. }
            ) {
                self.ensure_anim_running(hwnd);
                self.update_strips();
            }
        } else if self.panels.hovered {
            self.start_leave_timer(hwnd);
        }

        if !already_painted {
            self.invalidate();
        }
        action
    }

    fn activate_zone(&mut self, zone: HitZone) -> Option<MiniAction> {
        match zone {
            HitZone::Prev => Some(MiniAction::Previous),
            HitZone::PlayPause => Some(MiniAction::TogglePlay),
            HitZone::Next => Some(MiniAction::Next),
            HitZone::Like => {
                if self.snapshot.as_ref().is_some_and(|s| s.can_like) {
                    Some(MiniAction::ToggleLike)
                } else {
                    None
                }
            }
            HitZone::VolumeToggle => {
                self.panels.volume_open = !self.panels.volume_open;
                self.anim.bottom_info = 0.0;
                self.hide_bottom_strip();
                if let Some(hwnd) = self.hwnd {
                    self.sync_geometry_and_paint(hwnd);
                    self.ensure_anim_running(hwnd);
                    if self.top_strip_visible || self.anim.top_lyric > 0.005 {
                        self.update_strips();
                    }
                }
                None
            }
            HitZone::VolumeMute => Some(MiniAction::ToggleMute),
            HitZone::PlaylistToggle => {
                self.panels.playlist_open = !self.panels.playlist_open;
                self.anim.bottom_info = 0.0;
                self.hide_bottom_strip();
                if self.panels.playlist_open {
                    if let Some(snap) = &self.snapshot {
                        let active_row = snap
                            .queue
                            .iter()
                            .position(|t| t.index == snap.queue_at)
                            .or_else(|| {
                                usize::try_from(snap.queue_at)
                                    .ok()
                                    .filter(|&i| i < snap.queue.len())
                            });
                        if let Some(row) = active_row {
                            self.scroll_offset =
                                scroll_to_reveal(row, snap.queue.len(), self.scroll_offset);
                        } else {
                            self.scroll_offset = 0.0;
                        }
                    }
                }
                if let Some(hwnd) = self.hwnd {
                    self.sync_geometry_and_paint(hwnd);
                    self.ensure_anim_running(hwnd);
                    if self.top_strip_visible || self.anim.top_lyric > 0.005 {
                        self.update_strips();
                    }
                }
                None
            }
            HitZone::Close => Some(MiniAction::HideMini),
            HitZone::Restore => Some(MiniAction::RestoreMain),
            HitZone::PlaylistRow(row) => self
                .snapshot
                .as_ref()
                .and_then(|s| s.queue.get(row))
                .map(|track| MiniAction::PlayQueued(track.index)),
            HitZone::ResizeLeft
            | HitZone::ResizeRight
            | HitZone::VolumeSlider
            | HitZone::PlaylistScrollbar
            | HitZone::DragBar
            | HitZone::None => None,
        }
    }

    fn handle_mouse_wheel(
        &mut self,
        hwnd: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<MiniAction> {
        let delta = ((wparam.0 >> 16) & 0xffff) as i16;
        if delta == 0 {
            return None;
        }

        // `WM_MOUSEWHEEL` delivers screen coordinates in `lparam`.
        let mut pt = POINT {
            x: get_x_lparam(lparam),
            y: get_y_lparam(lparam),
        };
        if !unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool() {
            return None;
        }
        let lx = pt.x as f32 / self.scale;
        let ly = pt.y as f32 / self.scale;

        if self
            .layout
            .playlist_rect
            .is_some_and(|r| r.contains(lx, ly))
        {
            let track_count = self.track_count();
            let max_s = self.layout.max_scroll(track_count);
            let steps = delta as f32 / 120.0;
            let next = (self.scroll_offset - steps * PLAYLIST_ROW_HEIGHT * 1.5).clamp(0.0, max_s);
            if (next - self.scroll_offset).abs() > 0.01 {
                self.scroll_offset = next;
                self.hot =
                    self.layout
                        .hit_test(lx, ly, self.panels, track_count, self.scroll_offset);
                self.invalidate();
            }
            return None;
        }

        if self.layout.volume_btn.contains(lx, ly)
            || self
                .layout
                .volume_strip_rect
                .is_some_and(|r| r.contains(lx, ly))
        {
            return Some(MiniAction::StepVolume(delta > 0));
        }

        None
    }

    fn handle_set_cursor(&self, lparam: LPARAM) -> bool {
        if (lparam.0 & 0xffff) as u32 != HTCLIENT {
            return false;
        }

        let cursor_id = match self.drag {
            DragMode::ResizeLeft { .. } | DragMode::ResizeRight { .. } => IDC_SIZEWE,
            DragMode::Volume | DragMode::Scrollbar { .. } => IDC_HAND,
            DragMode::Move { .. } => IDC_ARROW,
            DragMode::None => match self.hot {
                HitZone::ResizeLeft | HitZone::ResizeRight => IDC_SIZEWE,
                HitZone::Prev
                | HitZone::PlayPause
                | HitZone::Next
                | HitZone::Like
                | HitZone::VolumeToggle
                | HitZone::PlaylistToggle
                | HitZone::Close
                | HitZone::Restore
                | HitZone::VolumeMute
                | HitZone::VolumeSlider
                | HitZone::PlaylistScrollbar
                | HitZone::PlaylistRow(_) => IDC_HAND,
                HitZone::DragBar | HitZone::None => IDC_ARROW,
            },
        };

        if let Ok(cursor) = unsafe { LoadCursorW(None, cursor_id) } {
            unsafe {
                let _ = SetCursor(Some(cursor));
            }
            true
        } else {
            false
        }
    }

    fn handle_dpi_changed(&mut self, wparam: WPARAM) {
        let dpi = (wparam.0 & 0xffff) as u32;
        if dpi > 0 {
            self.scale = (dpi as f32 / 96.0).max(0.5);
            self.last_rect = None;
            if self.in_size_move {
                self.invalidate();
            } else {
                self.sync_geometry();
                if self.top_strip_visible || self.bottom_strip_visible {
                    self.update_strips();
                }
            }
        }
    }

    fn handle_setting_change(&mut self, hwnd: HWND) {
        let Some(snap) = &self.snapshot else {
            return;
        };
        let new_dark = resolve_dark(&snap.appearance);
        if new_dark != self.dark {
            self.dark = new_dark;
            self.win10_acrylic_downgraded = false;
            self.win10_acrylic_active = apply_backdrop(hwnd, self.dark, self.blur);
            self.invalidate();
            if self.top_strip_visible || self.bottom_strip_visible {
                self.update_strips();
            }
        }
    }

    fn handle_capture_changed(&mut self, hwnd: HWND) {
        if self.native_moving || self.in_size_move {
            return;
        }
        let was_resizing = matches!(
            self.drag,
            DragMode::ResizeLeft { .. } | DragMode::ResizeRight { .. }
        );
        self.drag = DragMode::None;
        self.pressed_zone = HitZone::None;
        self.last_resize_at = None;
        self.restore_win10_acrylic(hwnd);
        if cursor_inside_window(hwnd) {
            if was_resizing {
                self.ensure_anim_running(hwnd);
                self.update_strips();
            }
        } else if self.panels.hovered {
            self.start_leave_timer(hwnd);
        }
    }
}

unsafe extern "system" fn strip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn wake_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_APP_WAKE {
        HOST.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(state) = guard.as_mut() {
                    state.handle_wake();
                }
            }
        });
        return LRESULT(0);
    }
    if msg == WM_APP_COVER_READY {
        HOST.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(state) = guard.as_mut() {
                    state.handle_cover_ready();
                }
            }
        });
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn mini_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            super::emit(MiniAction::HideMini);
            LRESULT(0)
        }
        WM_PAINT => {
            let painted = HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_paint(hwnd);
                        return true;
                    }
                }
                false
            });
            if painted {
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_MOUSEMOVE => {
            let outcome = HOST.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().map(|s| s.handle_mouse_move(hwnd, lparam)))
                    .unwrap_or(MoveOutcome::None)
            });
            match outcome {
                MoveOutcome::None => {}
                MoveOutcome::Emit(action) => super::emit(action),
                MoveOutcome::StartNativeMove => {
                    unsafe {
                        let _ = SendMessageW(
                            hwnd,
                            WM_NCLBUTTONDOWN,
                            Some(WPARAM(HTCAPTION as usize)),
                            Some(LPARAM(0)),
                        );
                    }
                    HOST.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(state) = guard.as_mut() {
                                state.finish_native_move_fallback(hwnd);
                            }
                        }
                    });
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_mouse_leave(hwnd);
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_LEAVE_ID => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_leave_timer(hwnd);
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_ANIM_ID => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_anim_timer();
                    }
                }
            });
            LRESULT(0)
        }
        WM_ENTERSIZEMOVE => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_enter_size_move();
                    }
                }
            });
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            let action = HOST.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().and_then(|s| s.handle_exit_size_move(hwnd)))
            });
            if let Some(action) = action {
                super::emit(action);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let action = HOST.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().and_then(|s| s.handle_lbutton_down(hwnd, lparam)))
            });
            if let Some(action) = action {
                super::emit(action);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let action = HOST.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().and_then(|s| s.handle_lbutton_up(hwnd, lparam)))
            });
            if let Some(action) = action {
                super::emit(action);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let action = HOST.with(|cell| {
                cell.try_borrow_mut().ok().and_then(|mut g| {
                    g.as_mut()
                        .and_then(|s| s.handle_mouse_wheel(hwnd, wparam, lparam))
                })
            });
            if let Some(action) = action {
                super::emit(action);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let handled = HOST.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.handle_set_cursor(lparam)))
                    .unwrap_or(false)
            });
            if handled {
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_DPICHANGED => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_dpi_changed(wparam);
                    }
                }
            });
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_setting_change(hwnd);
                    }
                }
            });
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        state.handle_capture_changed(hwnd);
                    }
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[inline]
fn get_x_lparam(lparam: LPARAM) -> i32 {
    (lparam.0 & 0xffff) as i16 as i32
}

#[inline]
fn get_y_lparam(lparam: LPARAM) -> i32 {
    ((lparam.0 >> 16) & 0xffff) as i16 as i32
}

fn window_scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        (dpi as f32 / 96.0).max(0.5)
    }
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rc = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rc) }.ok().map(|()| rc)
}

fn cursor_inside_window(hwnd: HWND) -> bool {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return false;
    }
    let Some(rc) = window_rect(hwnd) else {
        return false;
    };
    pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
}

fn monitor_work_area(pt: POINT) -> RECT {
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }
}

fn resolve_dark(appearance: &Appearance) -> bool {
    match appearance {
        Appearance::Dark => true,
        Appearance::Light => false,
        Appearance::System => system_prefers_dark(),
    }
}

fn system_prefers_dark() -> bool {
    let mut value: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    if status == ERROR_SUCCESS {
        value == 0
    } else {
        true
    }
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

fn prewarm_dwm_frame(hwnd: HWND) {
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let corner = DWMWCP_ROUNDSMALL;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast::<c_void>(),
            size_of_val(&corner) as u32,
        );
    }
}

/// Apply DWM backdrop & dark mode attributes. Returns `true` if Windows 10
/// `SetWindowCompositionAttribute` Acrylic fallback is currently active.
fn apply_backdrop(hwnd: HWND, dark: bool, blur: bool) -> bool {
    prewarm_dwm_frame(hwnd);

    let dark_mode = BOOL::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark_mode).cast::<c_void>(),
            size_of_val(&dark_mode) as u32,
        );
    }

    let backdrop = if blur {
        DWMSBT_TRANSIENTWINDOW
    } else {
        DWMSBT_NONE
    };
    let res = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const backdrop).cast::<c_void>(),
            size_of_val(&backdrop) as u32,
        )
    };
    if res.is_err() {
        apply_win10_accent(
            hwnd,
            if blur {
                ACCENT_ENABLE_ACRYLICBLURBEHIND
            } else {
                ACCENT_DISABLED
            },
        );
        blur
    } else {
        false
    }
}

fn apply_win10_accent(hwnd: HWND, accent_state: u32) {
    let Ok(user32) = (unsafe { GetModuleHandleW(w!("user32.dll")) }) else {
        return;
    };
    let Some(proc) = (unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) })
    else {
        return;
    };
    let set_wca: SetWindowCompositionAttributeFn = unsafe { std::mem::transmute(proc) };
    let mut policy = AccentPolicy {
        accent_state,
        accent_flags: 0,
        gradient_color: if accent_state == ACCENT_ENABLE_ACRYLICBLURBEHIND {
            0x0100_0000
        } else {
            0
        },
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: WCA_ACCENT_POLICY,
        pv_data: (&raw mut policy).cast::<c_void>(),
        cb_data: size_of::<AccentPolicy>(),
    };
    unsafe {
        let _ = set_wca(hwnd, &mut data);
    }
}
