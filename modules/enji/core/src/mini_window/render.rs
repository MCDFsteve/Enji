//! Native Direct2D + DirectWrite renderer for the Windows Enji Mini player window.
//!
//! Draws in physical pixels (`dpiX = 96.0, dpiY = 96.0`) by scaling all logical
//! DIPs from `MiniLayout` by `state.scale`, guaranteeing razor-sharp 1px
//! hairlines, rounded album covers, desktop-lyric-matched typography, crisp
//! vector icons, and virtualized 10-row playlist rendering over Acrylic glass or
//! solid surfaces.

use std::{cell::RefCell, collections::HashMap, ffi::c_void, mem::size_of, path::PathBuf, ptr};

use enji_protocol::enji::DesktopLyricEffect;
use image::imageops::FilterType;
use windows::{
    Win32::{
        Foundation::{COLORREF, D2DERR_RECREATE_TARGET, HWND, POINT, RECT, SIZE},
        Graphics::{
            Direct2D::{
                Common::{
                    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT,
                    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
                    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
                },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
                D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
                D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Bitmap,
                ID2D1DCRenderTarget, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1PathGeometry,
                ID2D1RenderTarget, ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
                DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{
                AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
                CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
                GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
            },
        },
        UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
    },
    core::{Error, Result, w},
};
use windows_numerics::Vector2;

use super::{
    MiniSnapshot,
    layout::{
        BOTTOM_INFO_HEIGHT, COVER_RADIUS, COVER_SIZE, HitZone, MiniLayout, MiniLyricStyle,
        MiniPalette, PLAYLIST_ROW_HEIGHT, PanelState, RectF, Rgba, SCROLLBAR_WIDTH,
        TOP_LYRIC_HEIGHT, ease_out_cubic,
    },
};

/// Fixed high-DPI pixel size used when decoding and rounding cached album art.
const COVER_CACHE_PX: u32 = 96;

/// Immutable frame inputs passed from the Win32 message loop into `Renderer::paint`.
pub struct RenderState<'a> {
    pub snapshot: &'a MiniSnapshot,
    pub layout: &'a MiniLayout,
    pub panels: PanelState,
    pub hot: HitZone,
    pub dark: bool,
    pub scale: f32,
    pub scroll_offset: f32,
}

/// CPU-decoded, rounded-corner premultiplied BGRA8 album cover ready for GPU upload.
pub struct DecodedCover {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Per-render-target solid-color brush cache (Direct2D brushes belong strictly to
/// the `ID2D1RenderTarget` that created them).
#[derive(Default)]
struct BrushCache {
    map: RefCell<HashMap<[u8; 4], ID2D1SolidColorBrush>>,
}

impl BrushCache {
    fn clear(&self) {
        self.map.borrow_mut().clear();
    }

    fn get(&self, target: &ID2D1RenderTarget, c: Rgba) -> Result<ID2D1SolidColorBrush> {
        let key = quantize_rgba(c);
        if let Some(cached) = self.map.borrow().get(&key) {
            return Ok(cached.clone());
        }
        let brush = unsafe {
            target.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: c[0],
                    g: c[1],
                    b: c[2],
                    a: c[3],
                },
                None,
            )?
        };
        let mut cache = self.map.borrow_mut();
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(key, brush.clone());
        Ok(brush)
    }
}

/// Cached 32bpp premultiplied BGRA DIB + `ID2D1DCRenderTarget` for a layered
/// floating strip popup window (`UpdateLayeredWindow` with `ULW_ALPHA`).
///
/// Reused across every hover animation frame with zero per-frame GDI/D2D allocations
/// unless the strip's physical dimensions `(width, height)` change.
struct LayeredStripSurface {
    width: i32,
    height: i32,
    mem_dc: HDC,
    bitmap: HBITMAP,
    prev_obj: HGDIOBJ,
    brush_cache: BrushCache,
    dc_target: Option<ID2D1DCRenderTarget>,
}

impl LayeredStripSurface {
    fn new(d2d: &ID2D1Factory, width: i32, height: i32) -> Result<Self> {
        let screen_dc = unsafe { GetDC(None) };
        let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
        unsafe {
            let _ = ReleaseDC(None, screen_dc);
        }
        if mem_dc.is_invalid() {
            return Err(Error::from_thread());
        }

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = ptr::null_mut();
        let bitmap = match unsafe {
            CreateDIBSection(
                Some(mem_dc),
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                None,
                0,
            )
        } {
            Ok(bmp) => bmp,
            Err(err) => {
                unsafe {
                    let _ = DeleteDC(mem_dc);
                }
                return Err(err);
            }
        };

        let prev_obj = unsafe { SelectObject(mem_dc, HGDIOBJ::from(bitmap)) };

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let dc_target = match unsafe { d2d.CreateDCRenderTarget(&rt_props) } {
            Ok(rt) => rt,
            Err(err) => {
                unsafe {
                    if !prev_obj.is_invalid() {
                        let _ = SelectObject(mem_dc, prev_obj);
                    }
                    let _ = DeleteObject(HGDIOBJ::from(bitmap));
                    let _ = DeleteDC(mem_dc);
                }
                return Err(err);
            }
        };

        unsafe {
            dc_target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            dc_target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }

        let rc = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        if let Err(err) = unsafe { dc_target.BindDC(mem_dc, &raw const rc) } {
            drop(dc_target);
            unsafe {
                if !prev_obj.is_invalid() {
                    let _ = SelectObject(mem_dc, prev_obj);
                }
                let _ = DeleteObject(HGDIOBJ::from(bitmap));
                let _ = DeleteDC(mem_dc);
            }
            return Err(err);
        }

        Ok(Self {
            width,
            height,
            mem_dc,
            bitmap,
            prev_obj,
            brush_cache: BrushCache::default(),
            dc_target: Some(dc_target),
        })
    }

    #[inline]
    fn dc_target(&self) -> &ID2D1DCRenderTarget {
        self.dc_target
            .as_ref()
            .expect("LayeredStripSurface dc_target alive until Drop")
    }
}

impl Drop for LayeredStripSurface {
    fn drop(&mut self) {
        // Release Direct2D child brushes and DC render target BEFORE destroying the bound GDI DC.
        self.brush_cache.clear();
        self.dc_target = None;
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.prev_obj.is_invalid() {
                    let _ = SelectObject(self.mem_dc, self.prev_obj);
                }
                if !self.bitmap.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ::from(self.bitmap));
                }
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

#[derive(Default)]
struct CoverCache {
    source_path: Option<PathBuf>,
    decoded: Option<DecodedCover>,
    bitmap: Option<ID2D1Bitmap>,
}

impl CoverCache {
    fn drop_gpu(&mut self) {
        self.bitmap = None;
    }

    fn get_or_upload(
        &mut self,
        target: &ID2D1HwndRenderTarget,
        expected_path: &Option<PathBuf>,
    ) -> Option<ID2D1Bitmap> {
        if expected_path.is_none() || self.source_path != *expected_path {
            return None;
        }

        if self.bitmap.is_none()
            && let Some(decoded) = self.decoded.as_ref()
        {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let size = D2D_SIZE_U {
                width: decoded.width,
                height: decoded.height,
            };
            self.bitmap = unsafe {
                target
                    .CreateBitmap(
                        size,
                        Some(decoded.bgra.as_ptr() as *const _),
                        decoded.width * 4,
                        &props,
                    )
                    .ok()
            };
        }

        self.bitmap.clone()
    }
}

/// Hardware-accelerated Direct2D / DirectWrite renderer for the Mini window.
pub struct Renderer {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    target_size: (u32, u32),
    cover: CoverCache,
    brush_cache: BrushCache,
    text_format_cache: RefCell<HashMap<(u32, i32, i32), IDWriteTextFormat>>,
    top_strip: Option<LayeredStripSurface>,
    bottom_strip: Option<LayeredStripSurface>,
}

impl Renderer {
    /// Initialize device-independent Direct2D and DirectWrite factories.
    pub fn new() -> Result<Self> {
        let d2d =
            unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite = unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self {
            d2d,
            dwrite,
            target: None,
            target_size: (0, 0),
            cover: CoverCache::default(),
            brush_cache: BrushCache::default(),
            text_format_cache: RefCell::new(HashMap::new()),
            top_strip: None,
            bottom_strip: None,
        })
    }

    /// Supply an asynchronously decoded album cover (or clear it) so `paint()`
    /// only uploads already-decoded BGRA pixels to GPU without blocking on I/O.
    pub fn set_decoded_cover(&mut self, path: Option<PathBuf>, decoded: Option<DecodedCover>) {
        self.cover.source_path = path;
        self.cover.decoded = decoded;
        self.cover.bitmap = None;
    }

    /// Release device-dependent render targets, brushes & GPU bitmaps (e.g. on device loss).
    pub fn reset_target(&mut self) {
        self.brush_cache.clear();
        self.cover.drop_gpu();
        self.target = None;
        self.target_size = (0, 0);
        self.top_strip = None;
        self.bottom_strip = None;
    }

    /// Render a complete frame into `hwnd` (`main_hwnd`).
    pub fn paint(
        &mut self,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        state: &RenderState<'_>,
    ) -> Result<()> {
        if width_px == 0 || height_px == 0 {
            return Ok(());
        }

        for attempt in 0..2 {
            let target = self.ensure_target(hwnd, width_px, height_px)?;
            let cover_bmp = self
                .cover
                .get_or_upload(&target, &state.snapshot.cover_path);

            unsafe {
                target.BeginDraw();
            }

            let draw_res = self.draw_scene(&target, width_px, height_px, state, cover_bmp.as_ref());
            let end_res = unsafe { target.EndDraw(None, None) };

            if let Err(err) = end_res {
                if err.code() == D2DERR_RECREATE_TARGET {
                    self.reset_target();
                    if attempt == 0 {
                        continue;
                    }
                }
                return Err(err);
            }

            return draw_res;
        }

        Ok(())
    }

    /// Render and present the layered top pull-out live lyric strip (`UpdateLayeredWindow`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint_top_strip(
        &mut self,
        strip_hwnd: HWND,
        pos: (i32, i32),
        width_px: i32,
        height_px: i32,
        progress: f32,
        snapshot: &MiniSnapshot,
        dark: bool,
        scale: f32,
    ) -> Result<()> {
        if width_px <= 0 || height_px <= 0 {
            return Ok(());
        }

        let e = ease_out_cubic(progress.clamp(0.0, 1.0));
        let s = scale.max(0.5);
        let palette = MiniPalette::resolve(dark, snapshot.blur);

        for attempt in 0..2 {
            ensure_strip_surface(&self.d2d, &mut self.top_strip, width_px, height_px)?;
            let surface = self.top_strip.as_ref().expect("top strip surface ensured");

            let bind_rc = RECT {
                left: 0,
                top: 0,
                right: width_px,
                bottom: height_px,
            };
            let transparent = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
            unsafe {
                let dc = surface.dc_target();
                dc.BindDC(surface.mem_dc, &raw const bind_rc)?;
                dc.BeginDraw();
                dc.Clear(Some(&raw const transparent));
            }

            let draw_res = if e > 0.001 {
                let w = width_px as f32;
                let h = height_px as f32;
                let inset = 2.0 * s;
                let card_h = (h * e).max(1.0);
                let left = inset;
                let right = (w - inset).max(left + 1.0);
                let top = h - card_h;
                let bottom = h;
                let card_rect = D2D_RECT_F {
                    left,
                    top,
                    right,
                    bottom,
                };
                let radius = (6.0 * s).min(card_h * 0.5).min((right - left) * 0.5);
                let target: &ID2D1RenderTarget = surface.dc_target();

                unsafe {
                    target.PushAxisAlignedClip(&card_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                let res = self.draw_top_strip_card(
                    target,
                    &surface.brush_cache,
                    card_rect,
                    radius,
                    h,
                    e,
                    snapshot,
                    &palette,
                    dark,
                    s,
                );
                unsafe {
                    target.PopAxisAlignedClip();
                }
                res
            } else {
                Ok(())
            };

            let end_res = unsafe { surface.dc_target().EndDraw(None, None) };
            if let Err(err) = end_res {
                if err.code() == D2DERR_RECREATE_TARGET {
                    self.top_strip = None;
                    if attempt == 0 {
                        continue;
                    }
                }
                return Err(err);
            }

            draw_res?;
            present_layered_surface(strip_hwnd, pos, width_px, height_px, surface.mem_dc)?;
            return Ok(());
        }

        Ok(())
    }

    /// Render and present the layered bottom pull-out song info strip (`UpdateLayeredWindow`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint_bottom_strip(
        &mut self,
        strip_hwnd: HWND,
        pos: (i32, i32),
        width_px: i32,
        height_px: i32,
        progress: f32,
        snapshot: &MiniSnapshot,
        dark: bool,
        scale: f32,
    ) -> Result<()> {
        if width_px <= 0 || height_px <= 0 {
            return Ok(());
        }

        let e = ease_out_cubic(progress.clamp(0.0, 1.0));
        let s = scale.max(0.5);
        let palette = MiniPalette::resolve(dark, snapshot.blur);

        for attempt in 0..2 {
            ensure_strip_surface(&self.d2d, &mut self.bottom_strip, width_px, height_px)?;
            let surface = self
                .bottom_strip
                .as_ref()
                .expect("bottom strip surface ensured");

            let bind_rc = RECT {
                left: 0,
                top: 0,
                right: width_px,
                bottom: height_px,
            };
            let transparent = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
            unsafe {
                let dc = surface.dc_target();
                dc.BindDC(surface.mem_dc, &raw const bind_rc)?;
                dc.BeginDraw();
                dc.Clear(Some(&raw const transparent));
            }

            let draw_res = if e > 0.001 {
                let w = width_px as f32;
                let h = height_px as f32;
                let inset = 2.0 * s;
                let card_h = (h * e).max(1.0);
                let left = inset;
                let right = (w - inset).max(left + 1.0);
                let top = 0.0;
                let bottom = card_h;
                let card_rect = D2D_RECT_F {
                    left,
                    top,
                    right,
                    bottom,
                };
                let radius = (6.0 * s).min(card_h * 0.5).min((right - left) * 0.5);
                let target: &ID2D1RenderTarget = surface.dc_target();

                unsafe {
                    target.PushAxisAlignedClip(&card_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                let res = self.draw_bottom_strip_card(
                    target,
                    &surface.brush_cache,
                    card_rect,
                    radius,
                    h,
                    e,
                    snapshot,
                    &palette,
                    s,
                );
                unsafe {
                    target.PopAxisAlignedClip();
                }
                res
            } else {
                Ok(())
            };

            let end_res = unsafe { surface.dc_target().EndDraw(None, None) };
            if let Err(err) = end_res {
                if err.code() == D2DERR_RECREATE_TARGET {
                    self.bottom_strip = None;
                    if attempt == 0 {
                        continue;
                    }
                }
                return Err(err);
            }

            draw_res?;
            present_layered_surface(strip_hwnd, pos, width_px, height_px, surface.mem_dc)?;
            return Ok(());
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_top_strip_card(
        &self,
        target: &ID2D1RenderTarget,
        brushes: &BrushCache,
        card_rect: D2D_RECT_F,
        radius: f32,
        strip_h_px: f32,
        alpha_mul: f32,
        snapshot: &MiniSnapshot,
        palette: &MiniPalette,
        dark: bool,
        s: f32,
    ) -> Result<()> {
        draw_floating_card_shell(target, brushes, card_rect, radius, palette, alpha_mul)?;
        let card_logical = RectF::new(
            card_rect.left / s,
            card_rect.top / s,
            card_rect.right / s,
            card_rect.bottom / s,
        );
        let lyric_style =
            MiniLyricStyle::from_settings(&snapshot.desktop_style, &snapshot.lyric_effect, dark);
        self.draw_styled_lyric_inner(
            target,
            brushes,
            card_logical,
            12.0,
            active_lyric_text(snapshot),
            &lyric_style,
            dark,
            alpha_mul,
            (strip_h_px / s).max(TOP_LYRIC_HEIGHT),
            s,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_bottom_strip_card(
        &self,
        target: &ID2D1RenderTarget,
        brushes: &BrushCache,
        card_rect: D2D_RECT_F,
        radius: f32,
        strip_h_px: f32,
        alpha_mul: f32,
        snapshot: &MiniSnapshot,
        palette: &MiniPalette,
        s: f32,
    ) -> Result<()> {
        draw_floating_card_shell(target, brushes, card_rect, radius, palette, alpha_mul)?;
        let card_logical = RectF::new(
            card_rect.left / s,
            card_rect.top / s,
            card_rect.right / s,
            card_rect.bottom / s,
        );
        self.draw_bottom_info_inner(
            target,
            brushes,
            card_logical,
            snapshot,
            palette,
            alpha_mul,
            (strip_h_px / s).max(BOTTOM_INFO_HEIGHT),
            s,
        )
    }

    fn ensure_target(
        &mut self,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
    ) -> Result<ID2D1HwndRenderTarget> {
        let size = (width_px.max(1), height_px.max(1));
        if let Some(target) = self.target.clone() {
            if self.target_size != size {
                let resize_res = unsafe {
                    target.Resize(&D2D_SIZE_U {
                        width: size.0,
                        height: size.1,
                    })
                };
                if resize_res.is_err() {
                    self.reset_target();
                } else {
                    self.target_size = size;
                    return Ok(target);
                }
            } else {
                return Ok(target);
            }
        }

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: size.0,
                height: size.1,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };

        let target = unsafe { self.d2d.CreateHwndRenderTarget(&rt_props, &hwnd_props)? };
        unsafe {
            target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }

        self.brush_cache.clear();
        self.cover.drop_gpu();
        self.target = Some(target.clone());
        self.target_size = size;
        Ok(target)
    }

    fn draw_scene(
        &self,
        target: &ID2D1HwndRenderTarget,
        width_px: u32,
        height_px: u32,
        state: &RenderState<'_>,
        cover_bmp: Option<&ID2D1Bitmap>,
    ) -> Result<()> {
        let s = state.scale.max(0.5);
        let palette = MiniPalette::resolve(state.dark, state.snapshot.blur);
        let layout = state.layout;
        let lyric_style = MiniLyricStyle::from_settings(
            &state.snapshot.desktop_style,
            &state.snapshot.lyric_effect,
            state.dark,
        );

        // Clear to fully transparent so Windows Acrylic glass shines through when blur == true.
        let clear = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        unsafe {
            target.Clear(Some(&raw const clear));
        }

        // 1. Core main bar surface + controls
        self.fill_rect(target, layout.main_bar_rect, s, palette.main_bg)?;
        self.draw_cover(target, layout.cover_rect, s, &palette, cover_bmp)?;

        if state.panels.shows_transport() {
            self.draw_transport(target, state, &palette, s)?;
        } else {
            self.draw_styled_lyric(
                target,
                &self.brush_cache,
                layout.center_rect,
                4.0,
                active_lyric_text(state.snapshot),
                &lyric_style,
                state.dark,
                1.0,
                layout.center_rect.height(),
                s,
            )?;
        }

        self.draw_right_cluster(target, state, &palette, s)?;

        // 2. Inline volume strip
        if let Some(vol_rect) = layout.volume_strip_rect {
            self.fill_rect(target, vol_rect, s, palette.strip_bg)?;
            self.draw_hairline_h(
                target,
                (vol_rect.top * s).round(),
                width_px as f32,
                palette.divider,
            )?;
            self.draw_volume_strip(target, state, &palette, s)?;
        }

        // 3. Playlist drawer
        if let Some(pl_rect) = layout.playlist_rect {
            self.draw_playlist(target, pl_rect, state, &palette, s)?;
            self.draw_hairline_h(
                target,
                (pl_rect.top * s).round(),
                width_px as f32,
                palette.divider,
            )?;
        }

        // 4. Crisp 1px inner window border
        let border_brush = self.brush(target, palette.border)?;
        let border_rect = D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: (width_px as f32) - 0.5,
            bottom: (height_px as f32) - 0.5,
        };
        unsafe {
            target.DrawRectangle(&border_rect, &border_brush, 1.0, None);
        }

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Main bar sections
    // -------------------------------------------------------------------------

    fn draw_cover(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        palette: &MiniPalette,
        cover_bmp: Option<&ID2D1Bitmap>,
    ) -> Result<()> {
        let d2d_rect = to_d2d_rect(rect, s);
        let radius = COVER_RADIUS * s;

        if let Some(bmp) = cover_bmp {
            unsafe {
                target.DrawBitmap(
                    bmp,
                    Some(&raw const d2d_rect),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            let border_brush = self.brush(target, palette.border)?;
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: d2d_rect.left + 0.5,
                    top: d2d_rect.top + 0.5,
                    right: d2d_rect.right - 0.5,
                    bottom: d2d_rect.bottom - 0.5,
                },
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                target.DrawRoundedRectangle(&rr, &border_brush, 1.0, None);
            }
            return Ok(());
        }

        // Placeholder rounded surface with subtle Enji accent tint + music note glyph
        let bg_color = [
            palette.accent[0],
            palette.accent[1],
            palette.accent[2],
            if palette.dark { 0.18 } else { 0.11 },
        ];
        let rim_color = [
            palette.accent[0],
            palette.accent[1],
            palette.accent[2],
            if palette.dark { 0.34 } else { 0.24 },
        ];
        let bg_brush = self.brush(target, bg_color)?;
        let rim_brush = self.brush(target, rim_color)?;
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            target.FillRoundedRectangle(&rr, &bg_brush);
            target.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: d2d_rect.left + 0.5,
                        top: d2d_rect.top + 0.5,
                        right: d2d_rect.right - 0.5,
                        bottom: d2d_rect.bottom - 0.5,
                    },
                    radiusX: radius,
                    radiusY: radius,
                },
                &rim_brush,
                1.0,
                None,
            );
        }

        self.draw_music_note_icon(target, rect, s, palette.accent)
    }

    fn draw_transport(
        &self,
        target: &ID2D1HwndRenderTarget,
        state: &RenderState<'_>,
        palette: &MiniPalette,
        s: f32,
    ) -> Result<()> {
        let layout = state.layout;

        // Prev (`|<`)
        if state.hot == HitZone::Prev {
            self.fill_rounded_rect(target, layout.prev_btn, 6.0, s, palette.btn_hover_bg)?;
        }
        self.draw_skip_icon(target, layout.prev_btn, s, palette.icon_primary, true)?;

        // Play / Pause circular ring + glyph
        self.draw_play_pause_button(
            target,
            layout.play_btn,
            state.snapshot.playing,
            state.hot == HitZone::PlayPause,
            palette,
            s,
        )?;

        // Next (`>|`)
        if state.hot == HitZone::Next {
            self.fill_rounded_rect(target, layout.next_btn, 6.0, s, palette.btn_hover_bg)?;
        }
        self.draw_skip_icon(target, layout.next_btn, s, palette.icon_primary, false)?;

        Ok(())
    }

    fn draw_play_pause_button(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        playing: bool,
        hot: bool,
        palette: &MiniPalette,
        s: f32,
    ) -> Result<()> {
        let cx = (rect.center_x() * s).round();
        let cy = (rect.center_y() * s).round();
        let ring_r = (rect.width().min(rect.height()) * 0.5 - 1.0) * s;
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: ring_r,
            radiusY: ring_r,
        };
        if hot {
            let hover_brush = self.brush(target, palette.btn_hover_bg)?;
            unsafe {
                target.FillEllipse(&ellipse, &hover_brush);
            }
        }
        let ring_brush = self.brush(
            target,
            if hot {
                palette.accent
            } else {
                palette.play_ring
            },
        )?;
        unsafe {
            target.DrawEllipse(&ellipse, &ring_brush, 1.25 * s, None);
        }

        let icon_brush = self.brush(target, palette.icon_primary)?;
        if playing {
            // Pause (`||`): integer-pixel-snapped symmetric bars with even total width
            // so both bars sit at exact symmetric distance from integer ring center `cx`.
            let bar_w = (3.0 * s).round().max(2.0);
            let bar_h = (11.0 * s).round().max(8.0);
            let gap = ((((3.0 * s).round().max(2.0) as i32) + 1) & !1) as f32;
            let total_w = bar_w * 2.0 + gap;
            let x0 = cx - total_w * 0.5;
            let y0 = (cy - bar_h * 0.5).round();
            let r = (0.8 * s).min(bar_w * 0.35);

            let left_bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x0,
                    top: y0,
                    right: x0 + bar_w,
                    bottom: y0 + bar_h,
                },
                radiusX: r,
                radiusY: r,
            };
            let right_bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x0 + bar_w + gap,
                    top: y0,
                    right: x0 + bar_w + gap + bar_w,
                    bottom: y0 + bar_h,
                },
                radiusX: r,
                radiusY: r,
            };
            unsafe {
                target.FillRoundedRectangle(&left_bar, &icon_brush);
                target.FillRoundedRectangle(&right_bar, &icon_brush);
            }
        } else {
            // Play: optically right-shifted solid triangle
            let geo = self.build_polygon(&[
                Vector2 {
                    X: cx - 3.2 * s,
                    Y: cy - 5.4 * s,
                },
                Vector2 {
                    X: cx + 5.2 * s,
                    Y: cy,
                },
                Vector2 {
                    X: cx - 3.2 * s,
                    Y: cy + 5.4 * s,
                },
            ])?;
            unsafe {
                target.FillGeometry(&geo, &icon_brush, None);
            }
        }

        Ok(())
    }

    fn draw_right_cluster(
        &self,
        target: &ID2D1HwndRenderTarget,
        state: &RenderState<'_>,
        palette: &MiniPalette,
        s: f32,
    ) -> Result<()> {
        let layout = state.layout;
        let snap = state.snapshot;

        // 1. Like (Heart)
        let like_hot = state.hot == HitZone::Like;
        if like_hot {
            self.fill_rounded_rect(target, layout.like_btn, 5.0, s, palette.btn_hover_bg)?;
        }
        let alpha_mul = if snap.can_like { 1.0 } else { 0.38 };
        if snap.liked {
            let color = with_alpha_mul(palette.accent, alpha_mul);
            self.draw_heart_icon(target, layout.like_btn, s, color, true)?;
        } else {
            let base = if like_hot && snap.can_like {
                palette.icon_primary
            } else {
                palette.icon_secondary
            };
            self.draw_heart_icon(
                target,
                layout.like_btn,
                s,
                with_alpha_mul(base, alpha_mul),
                false,
            )?;
        }

        // 2. Volume toggle
        let vol_hot = state.hot == HitZone::VolumeToggle;
        if vol_hot || state.panels.volume_open {
            self.fill_rounded_rect(target, layout.volume_btn, 5.0, s, palette.btn_hover_bg)?;
        }
        let vol_color = if state.panels.volume_open {
            palette.accent
        } else if vol_hot {
            palette.icon_primary
        } else {
            palette.icon_secondary
        };
        self.draw_speaker_icon(target, layout.volume_btn, s, snap.volume, vol_color)?;

        // 3. Playlist toggle
        let pl_hot = state.hot == HitZone::PlaylistToggle;
        if pl_hot || state.panels.playlist_open {
            self.fill_rounded_rect(target, layout.playlist_btn, 5.0, s, palette.btn_hover_bg)?;
        }
        let pl_color = if state.panels.playlist_open {
            palette.accent
        } else if pl_hot {
            palette.icon_primary
        } else {
            palette.icon_secondary
        };
        self.draw_playlist_icon(target, layout.playlist_btn, s, pl_color)?;

        // 4. Close (`×`)
        let close_hot = state.hot == HitZone::Close;
        if close_hot {
            self.fill_rounded_rect(target, layout.close_btn, 4.0, s, palette.close_hover_bg)?;
        }
        let close_color = if close_hot {
            [1.0, 1.0, 1.0, 1.0]
        } else {
            palette.icon_win_ctrl
        };
        self.draw_close_icon(target, layout.close_btn, s, close_color)?;

        // 5. Restore (`□`)
        let restore_hot = state.hot == HitZone::Restore;
        if restore_hot {
            self.fill_rounded_rect(target, layout.restore_btn, 4.0, s, palette.btn_hover_bg)?;
        }
        let restore_color = if restore_hot {
            palette.icon_primary
        } else {
            palette.icon_win_ctrl
        };
        self.draw_restore_icon(target, layout.restore_btn, s, restore_color)?;

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Expandable panels: Bottom info, Volume strip, Playlist drawer
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn draw_bottom_info_inner(
        &self,
        target: &ID2D1RenderTarget,
        brushes: &BrushCache,
        rect: RectF,
        snapshot: &MiniSnapshot,
        palette: &MiniPalette,
        alpha_mul: f32,
        min_box_h_logical: f32,
        s: f32,
    ) -> Result<()> {
        let pad_x = 12.0 * s;
        let max_w = (rect.width() * s - pad_x * 2.0).max(1.0);
        let layout_h_logical = rect.height().max(min_box_h_logical);
        let box_h = (layout_h_logical * s).max(1.0);
        let top_y = (rect.center_y() - layout_h_logical * 0.5) * s;
        let font_px = 12.0 * s;

        let title = snapshot.title.trim();
        let artists = snapshot.artists.trim();

        if !snapshot.has_song || (title.is_empty() && artists.is_empty()) {
            let fmt = self.create_text_format(
                font_px,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let layout = self.create_text_layout("未在播放", &fmt, max_w, box_h)?;
            let brush = brushes.get(target, with_alpha_mul(palette.text_muted, alpha_mul))?;
            unsafe {
                target.DrawTextLayout(
                    Vector2 {
                        X: rect.left * s + pad_x,
                        Y: top_y,
                    },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            return Ok(());
        }

        if artists.is_empty() {
            let fmt = self.create_text_format(
                font_px,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let layout = self.create_text_layout(title, &fmt, max_w, box_h)?;
            let brush = brushes.get(target, with_alpha_mul(palette.text_primary, alpha_mul))?;
            unsafe {
                target.DrawTextLayout(
                    Vector2 {
                        X: rect.left * s + pad_x,
                        Y: top_y,
                    },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            return Ok(());
        }

        let artist_part = format!(" - {artists}");
        let fmt = self.create_text_format(
            font_px,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;

        let title_natural = self.measure_width(title, &fmt, box_h)?;
        let artist_natural = self.measure_width(&artist_part, &fmt, box_h)?;

        let (title_budget, artist_budget) = if title_natural + artist_natural <= max_w {
            (title_natural + 1.0, artist_natural + 1.0)
        } else if artist_natural <= max_w * 0.36 {
            ((max_w - artist_natural).max(1.0), artist_natural + 1.0)
        } else if title_natural <= max_w * 0.64 {
            (title_natural + 1.0, (max_w - title_natural).max(1.0))
        } else {
            let tw = max_w * 0.64;
            (tw, (max_w - tw).max(1.0))
        };

        let title_layout = self.create_text_layout(title, &fmt, title_budget, box_h)?;
        let artist_layout = self.create_text_layout(&artist_part, &fmt, artist_budget, box_h)?;

        let title_w = text_layout_width(&title_layout)?.min(title_budget);
        let artist_w = text_layout_width(&artist_layout)?.min(artist_budget);
        let total_w = (title_w + artist_w).min(max_w);
        let start_x = rect.left * s + pad_x + ((max_w - total_w) * 0.5).max(0.0);

        let primary_brush = brushes.get(target, with_alpha_mul(palette.text_primary, alpha_mul))?;
        let secondary_brush =
            brushes.get(target, with_alpha_mul(palette.text_secondary, alpha_mul))?;
        unsafe {
            target.DrawTextLayout(
                Vector2 {
                    X: start_x,
                    Y: top_y,
                },
                &title_layout,
                &primary_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            target.DrawTextLayout(
                Vector2 {
                    X: start_x + title_w,
                    Y: top_y,
                },
                &artist_layout,
                &secondary_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }

        Ok(())
    }

    fn draw_volume_strip(
        &self,
        target: &ID2D1HwndRenderTarget,
        state: &RenderState<'_>,
        palette: &MiniPalette,
        s: f32,
    ) -> Result<()> {
        let Some(strip) = state.layout.volume_strip_rect else {
            return Ok(());
        };
        let Some(mute_btn) = state.layout.volume_mute_btn else {
            return Ok(());
        };
        let Some(track_rect) = state.layout.volume_track_rect else {
            return Ok(());
        };

        // 1. Left mute toggle button
        let mute_hot = state.hot == HitZone::VolumeMute;
        if mute_hot {
            self.fill_rounded_rect(target, mute_btn, 5.0, s, palette.btn_hover_bg)?;
        }
        let mute_color = if mute_hot {
            palette.icon_primary
        } else {
            palette.icon_secondary
        };
        self.draw_speaker_icon(target, mute_btn, s, state.snapshot.volume, mute_color)?;

        // 2. Slider track (matches `MiniLayout::volume_from_x` 6px horizontal inset)
        let pad = 6.0 * s;
        let track_left = track_rect.left * s + pad;
        let track_right = (track_rect.right * s - pad).max(track_left + 1.0);
        let span = track_right - track_left;
        let track_cy = track_rect.center_y() * s;
        let track_h = 4.0 * s;
        let track_r = track_h * 0.5;
        let track_top = track_cy - track_h * 0.5;
        let track_bottom = track_cy + track_h * 0.5;

        let track_brush = self.brush(target, palette.slider_track)?;
        let bg_rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: track_left,
                top: track_top,
                right: track_right,
                bottom: track_bottom,
            },
            radiusX: track_r,
            radiusY: track_r,
        };
        unsafe {
            target.FillRoundedRectangle(&bg_rr, &track_brush);
        }

        let frac = (state.snapshot.volume / 100.0).clamp(0.0, 1.0) as f32;
        let thumb_x = track_left + span * frac;
        let accent_brush = self.brush(target, palette.accent)?;

        if thumb_x > track_left + 0.5 {
            let fill_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: track_left,
                    top: track_top,
                    right: thumb_x,
                    bottom: track_bottom,
                },
                radiusX: track_r,
                radiusY: track_r,
            };
            unsafe {
                target.FillRoundedRectangle(&fill_rr, &accent_brush);
            }
        }

        // Circular thumb (11px diameter, slightly emphasized when hovered)
        let thumb_r = if state.hot == HitZone::VolumeSlider {
            6.0 * s
        } else {
            5.5 * s
        };
        let thumb_ellipse = D2D1_ELLIPSE {
            point: Vector2 {
                X: thumb_x,
                Y: track_cy,
            },
            radiusX: thumb_r,
            radiusY: thumb_r,
        };
        let thumb_fill = self.brush(target, [1.0, 1.0, 1.0, 1.0])?;
        unsafe {
            target.FillEllipse(&thumb_ellipse, &thumb_fill);
            target.DrawEllipse(&thumb_ellipse, &accent_brush, 1.5 * s, None);
        }

        // 3. Right percentage label
        let label_left = track_rect.right * s + 2.0 * s;
        let label_right = (strip.right * s - 10.0 * s).max(label_left + 1.0);
        let label_text = format!("{:.0}%", state.snapshot.volume.clamp(0.0, 100.0));
        let fmt = self.create_text_format(
            11.0 * s,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        )?;
        let layout = self.create_text_layout(
            &label_text,
            &fmt,
            label_right - label_left,
            strip.height() * s,
        )?;
        let label_brush = self.brush(target, palette.text_secondary)?;
        unsafe {
            target.DrawTextLayout(
                Vector2 {
                    X: label_left,
                    Y: strip.top * s,
                },
                &layout,
                &label_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }

        Ok(())
    }

    fn draw_playlist(
        &self,
        target: &ID2D1HwndRenderTarget,
        pl_rect: RectF,
        state: &RenderState<'_>,
        palette: &MiniPalette,
        s: f32,
    ) -> Result<()> {
        let clip_rect = to_d2d_rect(pl_rect, s);
        unsafe {
            target.PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let res = self.draw_playlist_inner(target, pl_rect, state, palette, s);
        unsafe {
            target.PopAxisAlignedClip();
        }
        res
    }

    fn draw_playlist_inner(
        &self,
        target: &ID2D1HwndRenderTarget,
        pl_rect: RectF,
        state: &RenderState<'_>,
        palette: &MiniPalette,
        s: f32,
    ) -> Result<()> {
        let queue = &state.snapshot.queue;

        if queue.is_empty() {
            self.fill_rect(target, pl_rect, s, palette.drawer_odd_bg)?;
            let fmt = self.create_text_format(
                12.0 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;
            let layout = self.create_text_layout(
                "播放列表为空",
                &fmt,
                (pl_rect.width() * s).max(1.0),
                (pl_rect.height() * s).max(1.0),
            )?;
            let brush = self.brush(target, palette.text_muted)?;
            unsafe {
                target.DrawTextLayout(
                    Vector2 {
                        X: pl_rect.left * s,
                        Y: pl_rect.top * s,
                    },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            return Ok(());
        }

        let scroll = state.scroll_offset.max(0.0);
        let first_row = (scroll / PLAYLIST_ROW_HEIGHT).floor().max(0.0) as usize;
        let last_slot = ((scroll + pl_rect.height()) / PLAYLIST_ROW_HEIGHT)
            .ceil()
            .max(0.0) as usize;

        // Shared text formats and brushes across all visible rows in this frame
        let title_normal_fmt = self.create_text_format(
            12.0 * s,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let title_active_fmt = self.create_text_format(
            12.0 * s,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let artist_fmt = self.create_text_format(
            11.2 * s,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let dur_fmt = self.create_text_format(
            11.0 * s,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        )?;

        let odd_brush = self.brush(target, palette.drawer_odd_bg)?;
        let even_brush = self.brush(target, palette.drawer_even_bg)?;
        let active_bg_brush = self.brush(target, palette.drawer_active_bg)?;
        let hover_bg_brush = self.brush(target, palette.drawer_hover_bg)?;
        let accent_brush = self.brush(target, palette.accent)?;
        let primary_brush = self.brush(target, palette.text_primary)?;
        let secondary_brush = self.brush(target, palette.text_secondary)?;
        let muted_brush = self.brush(target, palette.text_muted)?;

        // Right column geometry: reserve 10px for overlay scrollbar + 46px for duration
        let dur_right = (pl_rect.right - 10.0) * s;
        let dur_w = 46.0 * s;
        let dur_left = (dur_right - dur_w).max(pl_rect.left * s + 60.0 * s);
        let text_left = (pl_rect.left + 22.0) * s;
        let text_right = (dur_left - 8.0 * s).max(text_left + 20.0 * s);
        let text_span = (text_right - text_left).max(1.0);
        let row_h_px = PLAYLIST_ROW_HEIGHT * s;

        for row_idx in first_row..=last_slot {
            let row_top = pl_rect.top + row_idx as f32 * PLAYLIST_ROW_HEIGHT - scroll;
            let row_bottom = row_top + PLAYLIST_ROW_HEIGHT;
            if row_bottom <= pl_rect.top || row_top >= pl_rect.bottom {
                continue;
            }

            let row_rect = RectF::new(pl_rect.left, row_top, pl_rect.right, row_bottom);
            let row_d2d = to_d2d_rect(row_rect, s);

            // Zebra background
            let zebra = if row_idx % 2 == 0 {
                &odd_brush
            } else {
                &even_brush
            };
            unsafe {
                target.FillRectangle(&row_d2d, zebra);
            }

            let Some(track) = queue.get(row_idx) else {
                continue;
            };

            let is_active = track.index == state.snapshot.queue_at;
            if is_active {
                unsafe {
                    target.FillRectangle(&row_d2d, &active_bg_brush);
                }
            }
            if state.hot == HitZone::PlaylistRow(row_idx) {
                unsafe {
                    target.FillRectangle(&row_d2d, &hover_bg_brush);
                }
            }

            // Active row left gutter triangle (`x = 7..13px`)
            if is_active {
                let cy = row_rect.center_y() * s;
                let tri = self.build_polygon(&[
                    Vector2 {
                        X: (pl_rect.left + 7.5) * s,
                        Y: cy - 4.0 * s,
                    },
                    Vector2 {
                        X: (pl_rect.left + 13.5) * s,
                        Y: cy,
                    },
                    Vector2 {
                        X: (pl_rect.left + 7.5) * s,
                        Y: cy + 4.0 * s,
                    },
                ])?;
                unsafe {
                    target.FillGeometry(&tri, &accent_brush, None);
                }
            }

            let row_top_px = row_top * s;

            // Duration (right-aligned)
            if !track.duration.is_empty() {
                let dur_layout =
                    self.create_text_layout(&track.duration, &dur_fmt, dur_w, row_h_px)?;
                unsafe {
                    target.DrawTextLayout(
                        Vector2 {
                            X: dur_left,
                            Y: row_top_px,
                        },
                        &dur_layout,
                        &muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            }

            // Track title + inline secondary artist
            let title_fmt = if is_active {
                &title_active_fmt
            } else {
                &title_normal_fmt
            };
            let artists = track.artists.trim();

            if artists.is_empty() {
                let title_layout =
                    self.create_text_layout(&track.name, title_fmt, text_span, row_h_px)?;
                unsafe {
                    target.DrawTextLayout(
                        Vector2 {
                            X: text_left,
                            Y: row_top_px,
                        },
                        &title_layout,
                        &primary_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            } else {
                let artist_text = format!("  {artists}");
                let natural_artist_layout =
                    self.create_text_layout(&artist_text, &artist_fmt, text_span, row_h_px)?;
                let natural_artist_w = text_layout_width(&natural_artist_layout)?;
                // Give a short artist name only what it needs so long song titles use the rest;
                // when both are long, keep at least 38% for the artist and 62% for the title.
                let artist_budget = natural_artist_w.min(text_span * 0.38);
                let title_cap = (text_span - artist_budget).max(text_span * 0.50);
                let title_layout =
                    self.create_text_layout(&track.name, title_fmt, title_cap, row_h_px)?;
                let title_used = text_layout_width(&title_layout)?.min(title_cap);
                unsafe {
                    target.DrawTextLayout(
                        Vector2 {
                            X: text_left,
                            Y: row_top_px,
                        },
                        &title_layout,
                        &primary_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }

                let rem_w = text_span - title_used;
                if rem_w > 12.0 * s {
                    let artist_layout = if natural_artist_w <= rem_w {
                        natural_artist_layout
                    } else {
                        self.create_text_layout(&artist_text, &artist_fmt, rem_w, row_h_px)?
                    };
                    unsafe {
                        target.DrawTextLayout(
                            Vector2 {
                                X: text_left + title_used,
                                Y: row_top_px,
                            },
                            &artist_layout,
                            &secondary_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                    }
                }
            }
        }

        // Overlay pill scrollbar
        if let Some(thumb) = state
            .layout
            .scrollbar_thumb_rect(queue.len(), state.scroll_offset)
        {
            let mut sb_color = palette.scrollbar_thumb;
            if state.hot == HitZone::PlaylistScrollbar {
                sb_color[3] = (sb_color[3] + 0.18).min(0.60);
            }
            self.fill_rounded_rect(target, thumb, SCROLLBAR_WIDTH * 0.5, s, sb_color)?;
        }

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Styled live lyric text (Top floating strip + idle main bar)
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn draw_styled_lyric(
        &self,
        target: &ID2D1RenderTarget,
        brushes: &BrushCache,
        rect: RectF,
        pad_x_logical: f32,
        text: &str,
        style: &MiniLyricStyle,
        dark: bool,
        alpha_mul: f32,
        min_box_h_logical: f32,
        s: f32,
    ) -> Result<()> {
        let alpha_mul = alpha_mul.clamp(0.0, 1.0);
        if alpha_mul <= 0.001 {
            return Ok(());
        }
        let clip_rect = to_d2d_rect(rect, s);
        unsafe {
            target.PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let res = self.draw_styled_lyric_inner(
            target,
            brushes,
            rect,
            pad_x_logical,
            text,
            style,
            dark,
            alpha_mul,
            min_box_h_logical,
            s,
        );
        unsafe {
            target.PopAxisAlignedClip();
        }
        res
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_styled_lyric_inner(
        &self,
        target: &ID2D1RenderTarget,
        brushes: &BrushCache,
        rect: RectF,
        pad_x_logical: f32,
        text: &str,
        style: &MiniLyricStyle,
        dark: bool,
        alpha_mul: f32,
        min_box_h_logical: f32,
        s: f32,
    ) -> Result<()> {
        let pad_x = pad_x_logical * s;
        let max_w = (rect.width() * s - pad_x * 2.0).max(1.0);
        let layout_h_logical = rect.height().max(min_box_h_logical);
        let max_h = (layout_h_logical * s).max(1.0);
        let origin_x = rect.left * s + pad_x;
        let origin_y = (rect.center_y() - layout_h_logical * 0.5) * s;

        let fmt = self.create_text_format(
            style.font_size * s,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;
        let layout = self.create_text_layout(text, &fmt, max_w, max_h)?;

        match style.effect {
            DesktopLyricEffect::None => {}
            DesktopLyricEffect::Shadow => {
                let effect_rgba = with_alpha_mul(style.effect_color, alpha_mul);
                if effect_rgba[3] > 0.001 {
                    let shadow_brush = brushes.get(target, effect_rgba)?;
                    // Dark mode (white text): single clean soft drop shadow.
                    // Light mode (black text): single crisp subtle frosted highlight.
                    let (ox, oy) = if dark { (0.0, 1.0 * s) } else { (0.0, 0.9 * s) };
                    unsafe {
                        target.DrawTextLayout(
                            Vector2 {
                                X: origin_x + ox,
                                Y: origin_y + oy,
                            },
                            &layout,
                            &shadow_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                    }
                }
            }
            DesktopLyricEffect::Outline => {
                let effect_rgba = with_alpha_mul(style.effect_color, alpha_mul);
                if effect_rgba[3] > 0.001 {
                    let halo_brush = brushes.get(target, effect_rgba)?;
                    let d = 0.75 * s;
                    let diag = 0.55 * s;
                    let offsets = [
                        (-d, 0.0),
                        (d, 0.0),
                        (0.0, -d),
                        (0.0, d),
                        (-diag, -diag),
                        (diag, -diag),
                        (-diag, diag),
                        (diag, diag),
                    ];
                    for (ox, oy) in offsets {
                        unsafe {
                            target.DrawTextLayout(
                                Vector2 {
                                    X: origin_x + ox,
                                    Y: origin_y + oy,
                                },
                                &layout,
                                &halo_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            );
                        }
                    }
                }
            }
        }

        let fg_brush = brushes.get(target, with_alpha_mul(style.color, alpha_mul))?;
        unsafe {
            target.DrawTextLayout(
                Vector2 {
                    X: origin_x,
                    Y: origin_y,
                },
                &layout,
                &fg_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Crisp vector icon primitives
    // -------------------------------------------------------------------------

    fn draw_skip_icon(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        color: Rgba,
        is_prev: bool,
    ) -> Result<()> {
        let cx = rect.center_x() * s;
        let cy = rect.center_y() * s;
        let brush = self.brush(target, color)?;
        let bar_w = 1.8 * s;
        let half_h = 5.0 * s;

        if is_prev {
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 5.2 * s,
                    top: cy - half_h,
                    right: cx - 5.2 * s + bar_w,
                    bottom: cy + half_h,
                },
                radiusX: 0.7 * s,
                radiusY: 0.7 * s,
            };
            let tri = self.build_polygon(&[
                Vector2 {
                    X: cx - 2.6 * s,
                    Y: cy,
                },
                Vector2 {
                    X: cx + 5.0 * s,
                    Y: cy - half_h,
                },
                Vector2 {
                    X: cx + 5.0 * s,
                    Y: cy + half_h,
                },
            ])?;
            unsafe {
                target.FillRoundedRectangle(&bar, &brush);
                target.FillGeometry(&tri, &brush, None);
            }
        } else {
            let tri = self.build_polygon(&[
                Vector2 {
                    X: cx - 5.0 * s,
                    Y: cy - half_h,
                },
                Vector2 {
                    X: cx + 2.6 * s,
                    Y: cy,
                },
                Vector2 {
                    X: cx - 5.0 * s,
                    Y: cy + half_h,
                },
            ])?;
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx + 5.2 * s - bar_w,
                    top: cy - half_h,
                    right: cx + 5.2 * s,
                    bottom: cy + half_h,
                },
                radiusX: 0.7 * s,
                radiusY: 0.7 * s,
            };
            unsafe {
                target.FillGeometry(&tri, &brush, None);
                target.FillRoundedRectangle(&bar, &brush);
            }
        }

        Ok(())
    }

    fn draw_heart_icon(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        color: Rgba,
        filled: bool,
    ) -> Result<()> {
        let cx = rect.center_x() * s;
        let cy = rect.center_y() * s;
        let brush = self.brush(target, color)?;

        let geo = unsafe { self.d2d.CreatePathGeometry()? };
        let sink = unsafe { geo.Open()? };
        unsafe {
            sink.BeginFigure(
                Vector2 {
                    X: cx,
                    Y: cy + 5.2 * s,
                },
                if filled {
                    D2D1_FIGURE_BEGIN_FILLED
                } else {
                    D2D1_FIGURE_BEGIN_HOLLOW
                },
            );
            // Bottom tip -> left lobe -> top center dip
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: cx - 3.6 * s,
                    Y: cy + 2.7 * s,
                },
                point2: Vector2 {
                    X: cx - 6.6 * s,
                    Y: cy + 0.2 * s,
                },
                point3: Vector2 {
                    X: cx - 6.0 * s,
                    Y: cy - 2.6 * s,
                },
            });
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: cx - 5.4 * s,
                    Y: cy - 5.4 * s,
                },
                point2: Vector2 {
                    X: cx - 1.4 * s,
                    Y: cy - 5.6 * s,
                },
                point3: Vector2 {
                    X: cx,
                    Y: cy - 2.6 * s,
                },
            });
            // Top center dip -> right lobe -> bottom tip
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: cx + 1.4 * s,
                    Y: cy - 5.6 * s,
                },
                point2: Vector2 {
                    X: cx + 5.4 * s,
                    Y: cy - 5.4 * s,
                },
                point3: Vector2 {
                    X: cx + 6.0 * s,
                    Y: cy - 2.6 * s,
                },
            });
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: cx + 6.6 * s,
                    Y: cy + 0.2 * s,
                },
                point2: Vector2 {
                    X: cx + 3.6 * s,
                    Y: cy + 2.7 * s,
                },
                point3: Vector2 {
                    X: cx,
                    Y: cy + 5.2 * s,
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
        }

        if filled {
            unsafe {
                target.FillGeometry(&geo, &brush, None);
            }
        } else {
            unsafe {
                target.DrawGeometry(&geo, &brush, 1.35 * s, None);
            }
        }
        Ok(())
    }

    fn draw_speaker_icon(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        volume: f64,
        color: Rgba,
    ) -> Result<()> {
        let cx = rect.center_x() * s;
        let cy = rect.center_y() * s;
        let brush = self.brush(target, color)?;

        // Speaker cone body on the left half
        let body = self.build_polygon(&[
            Vector2 {
                X: cx - 6.0 * s,
                Y: cy - 2.2 * s,
            },
            Vector2 {
                X: cx - 3.4 * s,
                Y: cy - 2.2 * s,
            },
            Vector2 {
                X: cx - 0.2 * s,
                Y: cy - 5.0 * s,
            },
            Vector2 {
                X: cx - 0.2 * s,
                Y: cy + 5.0 * s,
            },
            Vector2 {
                X: cx - 3.4 * s,
                Y: cy + 2.2 * s,
            },
            Vector2 {
                X: cx - 6.0 * s,
                Y: cy + 2.2 * s,
            },
        ])?;
        unsafe {
            target.FillGeometry(&body, &brush, None);
        }

        let stroke = 1.3 * s;
        if volume < 1.0 {
            // Muted diagonal slash
            unsafe {
                target.DrawLine(
                    Vector2 {
                        X: cx - 5.8 * s,
                        Y: cy - 5.0 * s,
                    },
                    Vector2 {
                        X: cx + 5.4 * s,
                        Y: cy + 5.0 * s,
                    },
                    &brush,
                    stroke,
                    None,
                );
            }
            return Ok(());
        }

        // Inner sound wave arc
        self.draw_wave_arc(target, cx + 1.8 * s, cy, 2.5 * s, 2.8 * s, stroke, &brush)?;

        // Outer sound wave arc when volume >= 50%
        if volume >= 50.0 {
            self.draw_wave_arc(target, cx + 3.8 * s, cy, 3.6 * s, 4.8 * s, stroke, &brush)?;
        }

        Ok(())
    }

    fn draw_wave_arc(
        &self,
        target: &ID2D1HwndRenderTarget,
        x: f32,
        cy: f32,
        bulge: f32,
        half_h: f32,
        stroke: f32,
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let geo = unsafe { self.d2d.CreatePathGeometry()? };
        let sink = unsafe { geo.Open()? };
        unsafe {
            sink.BeginFigure(
                Vector2 {
                    X: x,
                    Y: cy - half_h,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: x + bulge,
                    Y: cy - half_h * 0.45,
                },
                point2: Vector2 {
                    X: x + bulge,
                    Y: cy + half_h * 0.45,
                },
                point3: Vector2 {
                    X: x,
                    Y: cy + half_h,
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            target.DrawGeometry(&geo, brush, stroke, None);
        }
        Ok(())
    }

    fn draw_playlist_icon(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        color: Rgba,
    ) -> Result<()> {
        let cx = rect.center_x() * s;
        let cy = rect.center_y() * s;
        let brush = self.brush(target, color)?;
        let stroke = 1.35 * s;
        let dot_r = 0.85 * s;

        for offset in [-3.6f32, 0.0, 3.6] {
            let y = cy + offset * s;
            let dot = D2D1_ELLIPSE {
                point: Vector2 {
                    X: cx - 5.0 * s,
                    Y: y,
                },
                radiusX: dot_r,
                radiusY: dot_r,
            };
            unsafe {
                target.FillEllipse(&dot, &brush);
                target.DrawLine(
                    Vector2 {
                        X: cx - 2.4 * s,
                        Y: y,
                    },
                    Vector2 {
                        X: cx + 5.6 * s,
                        Y: y,
                    },
                    &brush,
                    stroke,
                    None,
                );
            }
        }
        Ok(())
    }

    fn draw_close_icon(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        color: Rgba,
    ) -> Result<()> {
        let cx = rect.center_x() * s;
        let cy = rect.center_y() * s;
        let d = 3.5 * s;
        let brush = self.brush(target, color)?;
        let stroke = 1.25 * s;
        unsafe {
            target.DrawLine(
                Vector2 {
                    X: cx - d,
                    Y: cy - d,
                },
                Vector2 {
                    X: cx + d,
                    Y: cy + d,
                },
                &brush,
                stroke,
                None,
            );
            target.DrawLine(
                Vector2 {
                    X: cx + d,
                    Y: cy - d,
                },
                Vector2 {
                    X: cx - d,
                    Y: cy + d,
                },
                &brush,
                stroke,
                None,
            );
        }
        Ok(())
    }

    fn draw_restore_icon(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        color: Rgba,
    ) -> Result<()> {
        let cx = rect.center_x() * s;
        let cy = rect.center_y() * s;
        let half = 3.6 * s;
        let brush = self.brush(target, color)?;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - half,
                top: cy - half,
                right: cx + half,
                bottom: cy + half,
            },
            radiusX: 0.9 * s,
            radiusY: 0.9 * s,
        };
        unsafe {
            target.DrawRoundedRectangle(&rr, &brush, 1.2 * s, None);
        }
        Ok(())
    }

    fn draw_music_note_icon(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        color: Rgba,
    ) -> Result<()> {
        let cx = rect.center_x() * s;
        let cy = rect.center_y() * s;
        let brush = self.brush(target, color)?;
        let stroke = 1.6 * s;

        let left_head = D2D1_ELLIPSE {
            point: Vector2 {
                X: cx - 3.6 * s,
                Y: cy + 5.0 * s,
            },
            radiusX: 2.6 * s,
            radiusY: 2.0 * s,
        };
        let right_head = D2D1_ELLIPSE {
            point: Vector2 {
                X: cx + 4.2 * s,
                Y: cy + 3.6 * s,
            },
            radiusX: 2.6 * s,
            radiusY: 2.0 * s,
        };
        let beam = self.build_polygon(&[
            Vector2 {
                X: cx - 1.6 * s,
                Y: cy - 5.2 * s,
            },
            Vector2 {
                X: cx + 6.6 * s,
                Y: cy - 7.0 * s,
            },
            Vector2 {
                X: cx + 6.6 * s,
                Y: cy - 4.4 * s,
            },
            Vector2 {
                X: cx - 1.6 * s,
                Y: cy - 2.6 * s,
            },
        ])?;

        unsafe {
            target.FillEllipse(&left_head, &brush);
            target.FillEllipse(&right_head, &brush);
            target.DrawLine(
                Vector2 {
                    X: cx - 1.2 * s,
                    Y: cy + 4.6 * s,
                },
                Vector2 {
                    X: cx - 1.2 * s,
                    Y: cy - 4.8 * s,
                },
                &brush,
                stroke,
                None,
            );
            target.DrawLine(
                Vector2 {
                    X: cx + 6.2 * s,
                    Y: cy + 3.2 * s,
                },
                Vector2 {
                    X: cx + 6.2 * s,
                    Y: cy - 6.6 * s,
                },
                &brush,
                stroke,
                None,
            );
            target.FillGeometry(&beam, &brush, None);
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Direct2D / DirectWrite low-level helpers
    // -------------------------------------------------------------------------

    fn brush(&self, target: &ID2D1HwndRenderTarget, c: Rgba) -> Result<ID2D1SolidColorBrush> {
        self.brush_cache.get(target, c)
    }

    fn fill_rect(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        s: f32,
        color: Rgba,
    ) -> Result<()> {
        let brush = self.brush(target, color)?;
        let d2d_rect = to_d2d_rect(rect, s);
        unsafe {
            target.FillRectangle(&d2d_rect, &brush);
        }
        Ok(())
    }

    fn fill_rounded_rect(
        &self,
        target: &ID2D1HwndRenderTarget,
        rect: RectF,
        radius_logical: f32,
        s: f32,
        color: Rgba,
    ) -> Result<()> {
        let brush = self.brush(target, color)?;
        let r = radius_logical * s;
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(rect, s),
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            target.FillRoundedRectangle(&rr, &brush);
        }
        Ok(())
    }

    fn draw_hairline_h(
        &self,
        target: &ID2D1HwndRenderTarget,
        y_px: f32,
        width_px: f32,
        color: Rgba,
    ) -> Result<()> {
        let brush = self.brush(target, color)?;
        let rect = D2D_RECT_F {
            left: 1.0,
            top: y_px,
            right: (width_px - 1.0).max(1.0),
            bottom: y_px + 1.0,
        };
        unsafe {
            target.FillRectangle(&rect, &brush);
        }
        Ok(())
    }

    fn build_polygon(&self, points: &[Vector2]) -> Result<ID2D1PathGeometry> {
        let geo = unsafe { self.d2d.CreatePathGeometry()? };
        let sink = unsafe { geo.Open()? };
        if let Some((first, rest)) = points.split_first() {
            unsafe {
                sink.BeginFigure(*first, D2D1_FIGURE_BEGIN_FILLED);
                for pt in rest {
                    sink.AddLine(*pt);
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
        }
        unsafe {
            sink.Close()?;
        }
        Ok(geo)
    }

    fn create_text_format(
        &self,
        font_px: f32,
        weight: DWRITE_FONT_WEIGHT,
        alignment: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<IDWriteTextFormat> {
        let font_px = font_px.max(1.0);
        let key = ((font_px * 10.0).round() as u32, weight.0, alignment.0);
        if let Some(cached) = self.text_format_cache.borrow().get(&key) {
            return Ok(cached.clone());
        }
        let format = unsafe {
            self.dwrite.CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_px,
                w!("zh-CN"),
            )?
        };
        unsafe {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetTextAlignment(alignment)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                },
                &ellipsis,
            )?;
        }
        let mut cache = self.text_format_cache.borrow_mut();
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(key, format.clone());
        Ok(format)
    }

    fn create_text_layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        max_w: f32,
        max_h: f32,
    ) -> Result<IDWriteTextLayout> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            self.dwrite
                .CreateTextLayout(&utf16, format, max_w.max(1.0), max_h.max(1.0))
        }
    }

    fn measure_width(&self, text: &str, format: &IDWriteTextFormat, max_h: f32) -> Result<f32> {
        let layout = self.create_text_layout(text, format, 100_000.0, max_h)?;
        text_layout_width(&layout)
    }
}

// -----------------------------------------------------------------------------
// Layered floating strip helpers
// -----------------------------------------------------------------------------

fn ensure_strip_surface(
    d2d: &ID2D1Factory,
    slot: &mut Option<LayeredStripSurface>,
    width_px: i32,
    height_px: i32,
) -> Result<()> {
    let needs_create = match slot.as_ref() {
        Some(existing) => existing.width != width_px || existing.height != height_px,
        None => true,
    };
    if needs_create {
        *slot = None;
        *slot = Some(LayeredStripSurface::new(d2d, width_px, height_px)?);
    }
    Ok(())
}

fn draw_floating_card_shell(
    target: &ID2D1RenderTarget,
    brushes: &BrushCache,
    card_rect: D2D_RECT_F,
    radius: f32,
    palette: &MiniPalette,
    alpha_mul: f32,
) -> Result<()> {
    let bg_brush = brushes.get(target, with_alpha_mul(palette.floating_strip_bg, alpha_mul))?;
    let fill_rr = D2D1_ROUNDED_RECT {
        rect: card_rect,
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        target.FillRoundedRectangle(&fill_rr, &bg_brush);
    }

    let card_w = card_rect.right - card_rect.left;
    let card_h = card_rect.bottom - card_rect.top;
    if card_w >= 2.0 && card_h >= 2.0 {
        let border_brush = brushes.get(target, with_alpha_mul(palette.border, alpha_mul))?;
        let border_r = (radius - 0.5).max(0.0);
        let border_rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: card_rect.left + 0.5,
                top: card_rect.top + 0.5,
                right: card_rect.right - 0.5,
                bottom: card_rect.bottom - 0.5,
            },
            radiusX: border_r,
            radiusY: border_r,
        };
        unsafe {
            target.DrawRoundedRectangle(&border_rr, &border_brush, 1.0, None);
        }
    }

    Ok(())
}

fn present_layered_surface(
    strip_hwnd: HWND,
    pos: (i32, i32),
    width_px: i32,
    height_px: i32,
    mem_dc: HDC,
) -> Result<()> {
    let dst_pt = POINT { x: pos.0, y: pos.1 };
    let sz = SIZE {
        cx: width_px,
        cy: height_px,
    };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let screen_dc = unsafe { GetDC(None) };
    let res = unsafe {
        UpdateLayeredWindow(
            strip_hwnd,
            Some(screen_dc),
            Some(&raw const dst_pt),
            Some(&raw const sz),
            Some(mem_dc),
            Some(&raw const src_pt),
            COLORREF(0),
            Some(&raw const blend),
            ULW_ALPHA,
        )
    };
    unsafe {
        let _ = ReleaseDC(None, screen_dc);
    }
    res
}

// -----------------------------------------------------------------------------
// Pure helpers
// -----------------------------------------------------------------------------

#[inline]
fn quantize_rgba(c: Rgba) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn to_d2d_rect(r: RectF, s: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left * s,
        top: r.top * s,
        right: r.right * s,
        bottom: r.bottom * s,
    }
}

fn with_alpha_mul(mut c: Rgba, mul: f32) -> Rgba {
    c[3] = (c[3] * mul).clamp(0.0, 1.0);
    c
}

fn active_lyric_text(snapshot: &MiniSnapshot) -> &str {
    let lyric = snapshot.lyric_now.trim();
    if !lyric.is_empty() {
        return lyric;
    }
    let title = snapshot.title.trim();
    if !title.is_empty() {
        return title;
    }
    "Enji Music"
}

fn text_layout_width(layout: &IDWriteTextLayout) -> Result<f32> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe {
        layout.GetMetrics(&mut metrics)?;
    }
    Ok(metrics.widthIncludingTrailingWhitespace)
}

/// Pure-CPU cover decode & rounded-corner premultiply (safe to run on a background thread).
///
/// Decodes album cover art to a square premultiplied BGRA8 buffer with
/// anti-aliased rounded corners matching `COVER_RADIUS / COVER_SIZE`.
pub fn decode_rounded_cover(path: &std::path::Path) -> Option<DecodedCover> {
    let img = image::open(path).ok()?;
    let size = COVER_CACHE_PX;
    let rgba = img
        .resize_to_fill(size, size, FilterType::Triangle)
        .to_rgba8();

    let half = size as f32 * 0.5;
    let radius = (COVER_RADIUS / COVER_SIZE) * size as f32;
    let inner = half - radius;

    let mut bgra = Vec::with_capacity((size * size * 4) as usize);
    for (y, row) in rgba.rows().enumerate() {
        let dy = (y as f32 + 0.5 - half).abs() - inner;
        for (x, pixel) in row.enumerate() {
            let dx = (x as f32 + 0.5 - half).abs() - inner;
            // Exact signed distance to rounded square; smooth 1px AA ramp across edge.
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            let cov = (0.5 - dist).clamp(0.0, 1.0);

            let [r, g, b, a] = pixel.0;
            let alpha = (a as f32 / 255.0) * cov;
            bgra.push((b as f32 * alpha).round() as u8);
            bgra.push((g as f32 * alpha).round() as u8);
            bgra.push((r as f32 * alpha).round() as u8);
            bgra.push((alpha * 255.0).round() as u8);
        }
    }

    Some(DecodedCover {
        width: size,
        height: size,
        bgra,
    })
}
