//! Direct2D / DirectWrite drawing of themes. GPU accelerated; a frame is only
//! drawn when sensor values change or during page transitions.

use crate::config::{self, parse_color, Element, Page, Theme, Views};
use crate::glass::Glass;
use crate::sensors::{FmtOpts, Snapshot};
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use windows::core::{Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HWND, RECT};
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, ENUM_DATE_FORMATS_FLAGS, TIME_FORMAT_FLAGS};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows_numerics::{Matrix3x2, Vector2 as D2D_POINT_2F};

/// Process-wide factories.
pub struct Gfx {
    pub d2d: ID2D1Factory,
    pub dw: IDWriteFactory,
    pub wic: IWICImagingFactory,
    round: ID2D1StrokeStyle,
}

impl Gfx {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            let round = d2d.CreateStrokeStyle(&props, None)?;
            Ok(Gfx { d2d, dw, wic, round })
        }
    }
}

/// Canvas (theme units) -> window pixels, with rotation and fit.
fn canvas_matrix(theme: &Theme, rotation: u32, contain: bool, ww: f32, wh: f32) -> Matrix3x2 {
    let (tw, th) = (theme.width.max(1.0), theme.height.max(1.0));
    let rot = match rotation % 360 {
        90 => Matrix3x2 { M11: 0.0, M12: 1.0, M21: -1.0, M22: 0.0, M31: th, M32: 0.0 },
        180 => Matrix3x2 { M11: -1.0, M12: 0.0, M21: 0.0, M22: -1.0, M31: tw, M32: th },
        270 => Matrix3x2 { M11: 0.0, M12: -1.0, M21: 1.0, M22: 0.0, M31: 0.0, M32: tw },
        _ => ident(),
    };
    let (cw, ch) = if rotation % 180 == 90 { (th, tw) } else { (tw, th) };
    let (sx, sy, ox, oy) = if contain {
        let s = (ww / cw).min(wh / ch);
        (s, s, (ww - cw * s) / 2.0, (wh - ch * s) / 2.0)
    } else {
        (ww / cw, wh / ch, 0.0, 0.0)
    };
    mul(&rot, &Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: ox, M32: oy })
}

/// Window pixels -> theme units: where on the canvas a tap landed.
pub fn window_to_theme(theme: &Theme, rotation: u32, contain: bool, size: (f32, f32), p: (f32, f32)) -> (f32, f32) {
    let m = canvas_matrix(theme, rotation, contain, size.0.max(1.0), size.1.max(1.0));
    let det = m.M11 * m.M22 - m.M12 * m.M21;
    let (x, y) = (p.0 - m.M31, p.1 - m.M32);
    ((x * m.M22 - y * m.M21) / det, (y * m.M11 - x * m.M12) / det)
}

/// What a panel wants drawn this frame.
pub struct Frame<'a> {
    pub theme: &'a Theme,
    pub pages: &'a [Page],
    pub page: usize,
    /// Previous page and progress 0..1 while a transition runs.
    pub transition: Option<(usize, f32)>,
    pub rotation: u32,
    pub contain: bool,
    pub snap: &'a Snapshot,
    /// Current view of each interactive card.
    pub views: &'a Views,
    pub error: Option<&'a str>,
    /// False: only what moves has changed since the last frame (liquid glass).
    pub fresh: bool,
    /// Changes when the written numbers do.
    pub beat: u64,
}

/// Per-panel device resources (tied to one window).
pub struct Renderer {
    rt: Option<ID2D1RenderTarget>,
    hwnd_rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    bitmaps: HashMap<PathBuf, Option<ID2D1Bitmap>>,
    formats: HashMap<String, IDWriteTextFormat>,
    fonts: Option<IDWriteFontCollection>,
    dir: PathBuf,
    size: (u32, u32),
    /// GPU rendering is smoother for heavy animated themes but makes the
    /// process load the graphics driver (~50 MB more RAM).
    gpu: bool,
    offscreen: Option<(IWICBitmap, ID2D1RenderTarget, (u32, u32))>,
    glass: Option<Glass>,
    /// Liquid glass could not start: plain drawing instead.
    no_glass: bool,
    /// Where the panel is, to know what lies behind it.
    pub screen: Option<RECT>,
}

fn rectf(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}
fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { X: x, Y: y }
}
fn col(c: [f32; 4]) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] }
}
fn ident() -> Matrix3x2 {
    Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 }
}
/// `a` then `b`.
fn mul(a: &Matrix3x2, b: &Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}
fn translate(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 { M31: x, M32: y, ..ident() }
}
/// Clockwise rotation in degrees around (cx, cy).
fn rotate(deg: f32, cx: f32, cy: f32) -> Matrix3x2 {
    let (s, c) = deg.to_radians().sin_cos();
    Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: cx - cx * c + cy * s, M32: cy - cx * s - cy * c }
}
/// Point on a circle; angle in degrees, 0 = up, clockwise.
fn polar(cx: f32, cy: f32, r: f32, deg: f32) -> D2D_POINT_2F {
    let (s, c) = deg.to_radians().sin_cos();
    pt(cx + r * s, cy - r * c)
}

fn weight(v: &serde_json::Value) -> DWRITE_FONT_WEIGHT {
    let n = match v {
        serde_json::Value::Number(n) => n.as_i64().unwrap_or(400) as i32,
        serde_json::Value::String(s) => match s.to_lowercase().as_str() {
            "thin" => 100,
            "extralight" | "ultralight" => 200,
            "light" => 300,
            "medium" => 500,
            "semibold" | "demibold" => 600,
            "bold" => 700,
            "extrabold" | "ultrabold" => 800,
            "black" | "heavy" => 900,
            _ => 400,
        },
        _ => 400,
    };
    DWRITE_FONT_WEIGHT(n.clamp(1, 999))
}

/// Expands `{sensor.id:spec}`, `{time:HH:mm}` and `{date:dddd d MMMM}`.
pub fn expand(tpl: &str, snap: &Snapshot) -> String {
    let mut out = String::with_capacity(tpl.len() + 16);
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('{') {
            out.push('{');
            rest = r;
            continue;
        }
        let Some(end) = rest.find('}') else {
            out.push('{');
            break;
        };
        let token = &rest[..end];
        rest = &rest[end + 1..];
        let (key, spec) = token.split_once(':').unwrap_or((token, ""));
        let key = key.trim();
        match key {
            // {lang:Memory|Memoria}: English and Spanish, for themes that speak both.
            "lang" => {
                let (en, es) = spec.split_once('|').unwrap_or((spec, spec));
                out.push_str(if crate::i18n::lang() == crate::i18n::Lang::Es { es } else { en });
            }
            "time" => out.push_str(&local_format(true, spec)),
            "date" => out.push_str(&local_format(false, spec)),
            _ => match snap.get(key) {
                Some(s) if spec == "name" => out.push_str(&s.name),
                Some(s) => {
                    let o = FmtOpts::parse(spec);
                    let v = s.format(&o);
                    // Spanish writes decimals with a comma; texts such as driver versions stay as they are.
                    let comma = s.num().is_some() && !o.raw && crate::i18n::lang() == crate::i18n::Lang::Es;
                    out.push_str(&if comma { v.replace('.', ",") } else { v });
                }
                None => out.push_str("--"),
            },
        }
    }
    out.push_str(rest);
    out
}

/// Date/time in the user's language using Windows locale formatting.
fn local_format(time: bool, spec: &str) -> String {
    let fmt: Vec<u16> = spec.encode_utf16().chain(std::iter::once(0)).collect();
    let fmt_p = if spec.is_empty() { PCWSTR::null() } else { PCWSTR(fmt.as_ptr()) };
    let mut buf = [0u16; 128];
    let n = unsafe {
        if time {
            GetTimeFormatEx(PCWSTR::null(), TIME_FORMAT_FLAGS(if spec.is_empty() { 2 } else { 0 }), None, fmt_p, Some(&mut buf))
        } else {
            GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(if spec.is_empty() { 2 } else { 0 }), None, fmt_p, Some(&mut buf), PCWSTR::null())
        }
    };
    if n > 0 {
        String::from_utf16_lossy(&buf[..(n as usize - 1)])
    } else {
        String::new()
    }
}

pub fn threshold_color(el: &Element, v: Option<f64>, base: [f32; 4]) -> [f32; 4] {
    let Some(v) = v else { return base };
    let mut c = base;
    let mut best = f64::MIN;
    for t in &el.thresholds {
        if v >= t.value && t.value >= best {
            if let Some(tc) = parse_color(&t.color) {
                c = tc;
                best = t.value;
            }
        }
    }
    c
}

fn color_or(s: &Option<String>, default: &str) -> [f32; 4] {
    s.as_deref().and_then(parse_color).or_else(|| parse_color(default)).unwrap_or([1.0; 4])
}

impl Renderer {
    pub fn new(gpu: bool) -> Self {
        Renderer {
            gpu,
            offscreen: None,
            rt: None,
            hwnd_rt: None,
            brush: None,
            bitmaps: HashMap::new(),
            formats: HashMap::new(),
            fonts: None,
            dir: PathBuf::new(),
            size: (0, 0),
            glass: None,
            no_glass: false,
            screen: None,
        }
    }

    /// Call when the theme (folder) changes: drops cached images and fonts.
    pub fn set_theme_dir(&mut self, gfx: &Gfx, dir: &Path) {
        self.dir = dir.to_path_buf();
        self.bitmaps.clear();
        self.formats.clear();
        self.fonts = load_fonts(gfx, dir);
    }

    fn ensure_target(&mut self, gfx: &Gfx, hwnd: HWND) -> bool {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        let size = ((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
        if let (Some(_), Some(rt)) = (&self.rt, &self.hwnd_rt) {
            if size != self.size {
                unsafe {
                    let _ = rt.Resize(&D2D_SIZE_U { width: size.0, height: size.1 });
                }
                self.size = size;
            }
            return true;
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: if self.gpu { D2D1_RENDER_TARGET_TYPE_HARDWARE } else { D2D1_RENDER_TARGET_TYPE_SOFTWARE },
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width: size.0, height: size.1 },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        unsafe {
            let Ok(rt) = gfx.d2d.CreateHwndRenderTarget(&props, &hprops) else { return false };
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.brush = rt.CreateSolidColorBrush(&col([1.0; 4]), None).ok();
            self.rt = rt.cast().ok();
            self.hwnd_rt = Some(rt);
        }
        self.size = size;
        self.bitmaps.clear();
        true
    }

    /// Water ring at a point of the theme (liquid glass only).
    pub fn ripple(&mut self, x: f32, y: f32) {
        if let Some(g) = &mut self.glass {
            g.ripple(x, y);
        }
    }

    /// Draws a liquid glass frame, in the window or in memory.
    fn draw_glass(&mut self, gfx: &Gfx, hwnd: Option<HWND>, f: &Frame, w: u32, h: u32) -> windows::core::Result<()> {
        if self.glass.is_none() {
            self.glass = Some(Glass::new(std::env::var_os("MONIX_SAMPLE").is_some())?);
        }
        let mut g = self.glass.take().unwrap();
        let (rt, new) = g.begin(&gfx.d2d, hwnd, w, h, f.fresh)?;
        if new {
            self.bitmaps.clear();
            self.offscreen = None;
            self.brush = unsafe { rt.as_ref().unwrap().CreateSolidColorBrush(&col([1.0; 4]), None).ok() };
        }
        self.size = (w, h);
        self.glass = Some(g); // `paint` leaves glass and fluid out while this is set
        if let Some(rt) = &rt {
            if !self.paint(gfx, rt, f) {
                return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::D2DERR_RECREATE_TARGET));
            }
        }
        let base = canvas_matrix(f.theme, f.rotation, f.contain, w as f32, h as f32);
        self.glass.as_mut().unwrap().finish(f, &base, &self.dir, self.screen, rt.is_some())
    }

    fn drop_glass(&mut self) {
        if self.glass.take().is_some() {
            self.brush = None;
            self.bitmaps.clear();
            self.offscreen = None;
        }
    }

    pub fn draw(&mut self, gfx: &Gfx, hwnd: HWND, f: &Frame) {
        if f.theme.is_glass() && !self.no_glass {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rc);
            }
            let (w, h) = ((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
            let started = self.glass.is_some();
            if self.draw_glass(gfx, Some(hwnd), f, w, h).is_err() {
                // Lost device: start again next frame. Never worked: do without.
                self.drop_glass();
                self.no_glass = !started;
            }
            return;
        }
        if !self.ensure_target(gfx, hwnd) {
            return;
        }
        let rt = self.rt.clone().unwrap();
        if !self.paint(gfx, &rt, f) {
            // Device lost (driver update, GPU reset...): rebuild next frame.
            self.rt = None;
            self.hwnd_rt = None;
            self.brush = None;
            self.bitmaps.clear();
        }
    }

    /// Renders a frame into memory as premultiplied RGBA (used by the editor).
    /// Keeps the offscreen target between calls so images stay cached.
    pub fn draw_to_rgba(&mut self, gfx: &Gfx, f: &Frame, w: u32, h: u32) -> Option<Vec<u8>> {
        let (w, h) = (w.max(1), h.max(1));
        if f.theme.is_glass() && !self.no_glass {
            let started = self.glass.is_some();
            if self.draw_glass(gfx, None, f, w, h).is_ok() {
                return self.glass.as_ref().and_then(|g| g.read());
            }
            self.drop_glass();
            self.no_glass = !started;
        }
        self.drop_glass();
        unsafe {
            if self.offscreen.as_ref().map(|o| o.2) != Some((w, h)) {
                let bmp = gfx.wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).ok()?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                };
                let rt = gfx.d2d.CreateWicBitmapRenderTarget(&bmp, &props).ok()?;
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                self.brush = rt.CreateSolidColorBrush(&col([1.0; 4]), None).ok();
                self.bitmaps.clear();
                self.offscreen = Some((bmp, rt, (w, h)));
            }
            let (bmp, rt, _) = self.offscreen.clone()?;
            self.size = (w, h);
            self.paint(gfx, &rt, f);
            let lock = bmp.Lock(&WICRect { X: 0, Y: 0, Width: w as i32, Height: h as i32 }, WICBitmapLockRead.0 as u32).ok()?;
            let stride = lock.GetStride().ok()? as usize;
            let mut size = 0u32;
            let mut ptr = std::ptr::null_mut();
            lock.GetDataPointer(&mut size, &mut ptr).ok()?;
            let src = std::slice::from_raw_parts(ptr, size as usize);
            let mut out = vec![0u8; (w * h * 4) as usize];
            for y in 0..h as usize {
                let row = &src[y * stride..y * stride + w as usize * 4];
                let dst = &mut out[y * w as usize * 4..(y + 1) * w as usize * 4];
                for (d, s) in dst.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                    d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
                }
            }
            Some(out)
        }
    }

    /// Bounding box (x, y, w, h) of an element in theme units, measuring
    /// auto-sized text. Used for selection in the editor.
    pub fn element_bounds(&mut self, gfx: &Gfx, theme: &Theme, el: &Element, snap: &Snapshot) -> [f32; 4] {
        match el.kind.as_str() {
            "line" => {
                let t = el.thickness.max(6.0);
                let (x0, x1) = (el.x.min(el.x + el.w), el.x.max(el.x + el.w));
                let (y0, y1) = (el.y.min(el.y + el.h), el.y.max(el.y + el.h));
                [x0 - t / 2.0, y0 - t / 2.0, (x1 - x0) + t, (y1 - y0) + t]
            }
            "text" if el.w <= 0.0 || el.h <= 0.0 => unsafe {
                let text = expand(&el.text, snap);
                let family = el.font.clone().unwrap_or_else(|| theme.font.clone());
                let Some(fmt) = self.text_format(gfx, &family, el.size, weight(&el.weight), el.italic, el.w > 0.0) else {
                    return [el.x, el.y, 40.0, el.size];
                };
                let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                let w: Vec<u16> = if text.is_empty() { crate::i18n::tr("Text").encode_utf16().collect() } else { text.encode_utf16().collect() };
                let maxw = if el.w > 0.0 { el.w } else { 10000.0 };
                let Ok(layout) = gfx.dw.CreateTextLayout(&w, &fmt, maxw, 10000.0) else { return [el.x, el.y, 40.0, el.size] };
                let mut m = DWRITE_TEXT_METRICS::default();
                let _ = layout.GetMetrics(&mut m);
                let tw = if el.w > 0.0 { el.w } else { m.widthIncludingTrailingWhitespace.max(4.0) };
                let th = if el.h > 0.0 { el.h } else { m.height.max(4.0) };
                let x = if el.w > 0.0 {
                    el.x
                } else {
                    match el.align.as_str() {
                        "center" => el.x - tw / 2.0,
                        "right" => el.x - tw,
                        _ => el.x,
                    }
                };
                [x, el.y, tw, th]
            },
            "pages" => [el.x, el.y, el.w.max(20.0), el.h.max(8.0)],
            "image" if el.w <= 0.0 || el.h <= 0.0 => [el.x, el.y, 64.0, 64.0],
            _ => [el.x, el.y, el.w.max(2.0), el.h.max(2.0)],
        }
    }

    /// Renders one frame into a PNG file (theme previews, screenshots).
    pub fn draw_to_png(&mut self, gfx: &Gfx, f: &Frame, w: u32, h: u32, path: &Path) -> windows::core::Result<()> {
        if f.theme.is_glass() && self.draw_to_rgba(gfx, f, w, h).is_some() && self.glass.is_some() {
            let dir = self.dir.clone();
            if std::env::var_os("MONIX_SAMPLE").is_none() {
                self.glass.as_mut().unwrap().wait_backdrop(f.theme, &dir, self.screen);
            }
            if let Some(mut px) = self.draw_to_rgba(gfx, f, w, h) {
                px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                unsafe {
                    let bmp = gfx.wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, &px)?;
                    return save_png(gfx, &bmp, w, h, path);
                }
            }
        }
        unsafe {
            let bmp = gfx.wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = gfx.d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let saved = (self.brush.take(), std::mem::take(&mut self.bitmaps), self.size);
            self.brush = rt.CreateSolidColorBrush(&col([1.0; 4]), None).ok();
            self.size = (w, h);
            self.paint(gfx, &rt, f);
            (self.brush, self.bitmaps, self.size) = saved;

            save_png(gfx, &bmp, w, h, path)
        }
    }

    /// Draws a frame; returns false if the device was lost.
    fn paint(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, f: &Frame) -> bool {
        let (ww, wh) = (self.size.0 as f32, self.size.1 as f32);
        let (tw, th) = (f.theme.width.max(1.0), f.theme.height.max(1.0));

        let base = canvas_matrix(f.theme, f.rotation, f.contain, ww, wh);

        unsafe {
            rt.BeginDraw();
            rt.SetTransform(&ident());
            // Liquid glass wants only text and graphs, on a transparent layer.
            let glass = self.glass.is_some();
            rt.Clear(Some(&col([0.0, 0.0, 0.0, if glass { 0.0 } else { 1.0 }])));
            rt.SetTransform(&base);
            rt.PushAxisAlignedClip(&rectf(0.0, 0.0, tw, th), D2D1_ANTIALIAS_MODE_ALIASED);

            match f.transition.filter(|_| !glass) {
                Some((from, t)) if f.theme.transition == "fade" => {
                    self.draw_page(gfx, rt, f, from, &base);
                    if let Ok(layer) = rt.CreateLayer(None) {
                        let params = D2D1_LAYER_PARAMETERS {
                            contentBounds: rectf(-1e6, -1e6, 2e6, 2e6),
                            geometricMask: ManuallyDrop::new(None),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: ident(),
                            opacity: t,
                            opacityBrush: ManuallyDrop::new(None),
                            layerOptions: D2D1_LAYER_OPTIONS_NONE,
                        };
                        rt.PushLayer(&params, &layer);
                        self.draw_page(gfx, rt, f, f.page, &base);
                        rt.PopLayer();
                    } else {
                        self.draw_page(gfx, rt, f, f.page, &base);
                    }
                }
                Some((from, t)) => {
                    let off = t * tw;
                    let m_old = mul(&translate(-off, 0.0), &base);
                    let m_new = mul(&translate(tw - off, 0.0), &base);
                    rt.SetTransform(&m_old);
                    self.draw_page(gfx, rt, f, from, &m_old);
                    rt.SetTransform(&m_new);
                    self.draw_page(gfx, rt, f, f.page, &m_new);
                    rt.SetTransform(&base);
                }
                None => self.draw_page(gfx, rt, f, f.page, &base),
            }

            self.draw_list(gfx, rt, f, &f.theme.overlay, config::OVERLAY, &base);
            if let Some(err) = f.error {
                self.draw_error(gfx, rt, tw, err);
            }
            rt.PopAxisAlignedClip();
            rt.EndDraw(None, None).is_ok()
        }
    }

    unsafe fn draw_page(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, f: &Frame, idx: usize, m: &Matrix3x2) {
        let (tw, th) = (f.theme.width, f.theme.height);
        let page = f.pages.get(idx);
        if self.glass.is_none() {
        let bg = page.and_then(|p| p.background.clone()).unwrap_or_else(|| f.theme.background.clone());
        self.fill(rt, rectf(0.0, 0.0, tw, th), parse_color(&bg).unwrap_or([0.0, 0.0, 0.0, 1.0]));
        let img = page.and_then(|p| p.background_image.clone()).unwrap_or_else(|| f.theme.background_image.clone());
        if !img.is_empty() {
            if let Some(b) = self.bitmap(gfx, rt, &img) {
                rt.DrawBitmap(&b, Some(&rectf(0.0, 0.0, tw, th)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
        }
        if let Some(p) = page {
            self.draw_list(gfx, rt, f, &p.elements, idx, m);
        }
    }

    unsafe fn draw_list(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, f: &Frame, list: &[Element], page: usize, m: &Matrix3x2) {
        for el in list.iter().filter(|e| config::shown(e, page, f.views)) {
            // Dots inside a card with several views count its views.
            let n = if el.kind == "pages" { config::view_count(list, &el.group) } else { 0 };
            let dots = if n > 1 { (n as usize, config::current_view(f.views, page, &el.group) as usize - 1) } else { (f.pages.len(), f.page) };
            self.draw_element(gfx, rt, f, el, dots, m);
        }
    }

    unsafe fn fill(&self, rt: &ID2D1RenderTarget, r: D2D_RECT_F, c: [f32; 4]) {
        if let Some(b) = &self.brush {
            b.SetColor(&col(c));
            rt.FillRectangle(&r, b);
        }
    }

    fn brush(&self, c: [f32; 4], opacity: f32) -> &ID2D1SolidColorBrush {
        let b = self.brush.as_ref().unwrap();
        unsafe {
            b.SetColor(&col([c[0], c[1], c[2], c[3] * opacity]));
        }
        b
    }

    unsafe fn rounded(&self, rt: &ID2D1RenderTarget, r: D2D_RECT_F, radius: f32, c: [f32; 4], op: f32) {
        if c[3] <= 0.0 || r.right <= r.left || r.bottom <= r.top {
            return;
        }
        let b = self.brush(c, op);
        if radius > 0.0 {
            let rad = radius.min((r.right - r.left) / 2.0).min((r.bottom - r.top) / 2.0);
            rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, b);
        } else {
            rt.FillRectangle(&r, b);
        }
    }

    unsafe fn draw_element(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, f: &Frame, el: &Element, dots: (usize, usize), m: &Matrix3x2) {
        let sensor = (!el.sensor.is_empty()).then(|| f.snap.get(&el.sensor)).flatten();
        let value = sensor.and_then(|s| s.num());
        let op = el.opacity.clamp(0.0, 1.0);
        let moved;
        let el = if (el.move_x, el.move_y) != (0.0, 0.0) {
            let (min, max) = range(el, sensor.map(|s| (s.unit, &s.hist)));
            let k = ((value.unwrap_or(min) - min) / (max - min)).clamp(0.0, 1.0) as f32;
            moved = Element { x: el.x + el.move_x * k, y: el.y + el.move_y * k, ..el.clone() };
            &moved
        } else {
            el
        };
        match el.kind.as_str() {
            // The shader draws these; without it, a plain version.
            "glass" | "liquid" if self.glass.is_some() => {}
            "glass" => {
                let r = rectf(el.x, el.y, el.w, el.h);
                self.rounded(rt, r, el.radius, color_or(&el.color, "#0D121F99"), op);
                rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: el.radius, radiusY: el.radius }, self.brush([1.0, 1.0, 1.0, 0.25], op), 1.0, None);
            }
            "liquid" => self.draw_bar(rt, el, sensor.map(|s| (s.unit, &s.hist)), value, op),
            "text" => self.draw_text(gfx, rt, f, el, value, op),
            "rect" | "ellipse" => {
                let r = rectf(el.x, el.y, el.w, el.h);
                let fillc = threshold_color(el, value, color_or(&el.color, "#FFFFFF"));
                let b = self.brush(fillc, op);
                if el.kind == "ellipse" {
                    let e = D2D1_ELLIPSE { point: pt(el.x + el.w / 2.0, el.y + el.h / 2.0), radiusX: el.w / 2.0, radiusY: el.h / 2.0 };
                    if fillc[3] > 0.0 {
                        rt.FillEllipse(&e, b);
                    }
                    if let Some(s) = el.stroke.as_deref().and_then(parse_color) {
                        rt.DrawEllipse(&e, self.brush(s, op), el.stroke_width, None);
                    }
                } else {
                    self.rounded(rt, r, el.radius, fillc, op);
                    if let Some(s) = el.stroke.as_deref().and_then(parse_color) {
                        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: el.radius, radiusY: el.radius };
                        rt.DrawRoundedRectangle(&rr, self.brush(s, op), el.stroke_width, None);
                    }
                }
            }
            "line" => {
                let c = threshold_color(el, value, color_or(&el.color, "#FFFFFF"));
                rt.DrawLine(pt(el.x, el.y), pt(el.x + el.w, el.y + el.h), self.brush(c, op), el.thickness.max(0.5), &gfx.round);
            }
            "image" => {
                if let Some(b) = self.bitmap(gfx, rt, &el.image) {
                    let r = if el.w > 0.0 && el.h > 0.0 {
                        rectf(el.x, el.y, el.w, el.h)
                    } else {
                        let s = b.GetSize();
                        rectf(el.x, el.y, s.width, s.height)
                    };
                    rt.DrawBitmap(&b, Some(&r), op, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                }
            }
            "bar" => self.draw_bar(rt, el, sensor.map(|s| (s.unit, &s.hist)), value, op),
            "graph" => self.draw_graph(gfx, rt, el, sensor.map(|s| (s.unit, &s.hist)), op),
            "gauge" => self.draw_gauge(gfx, rt, el, sensor.map(|s| (s.unit, &s.hist)), value, op, m),
            "pages" => {
                let (n, on_i) = dots;
                if n < 2 {
                    return;
                }
                let d = if el.h > 0.0 { el.h } else { 10.0 };
                let gap = d * 0.8;
                let total = n as f32 * d + (n - 1) as f32 * gap;
                let x0 = el.x + (el.w - total) / 2.0;
                let on = color_or(&el.color, "#FFFFFF");
                let off = color_or(&el.background, "#FFFFFF40");
                for i in 0..n {
                    let c = if i == on_i { on } else { off };
                    let cx = x0 + i as f32 * (d + gap) + d / 2.0;
                    let e = D2D1_ELLIPSE { point: pt(cx, el.y + d / 2.0), radiusX: d / 2.0, radiusY: d / 2.0 };
                    rt.FillEllipse(&e, self.brush(c, op));
                }
            }
            _ => {}
        }
    }

    unsafe fn text_format(&mut self, gfx: &Gfx, family: &str, size: f32, weight: DWRITE_FONT_WEIGHT, italic: bool, wrap: bool) -> Option<IDWriteTextFormat> {
        let key = format!("{family}|{size}|{}|{italic}|{wrap}", weight.0);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        let wname: Vec<u16> = family.encode_utf16().chain(std::iter::once(0)).collect();
        // Use the theme's own fonts when the family lives there.
        let coll = self.fonts.as_ref().filter(|c| {
            let (mut idx, mut exists) = (0u32, BOOL(0));
            c.FindFamilyName(PCWSTR(wname.as_ptr()), &mut idx, &mut exists).is_ok() && exists.as_bool()
        });
        // Windows keeps widths inside the family: "Bahnschrift Condensed" is Bahnschrift, narrower.
        let mut stretch = DWRITE_FONT_STRETCH_NORMAL;
        let mut wname = wname;
        if coll.is_none() {
            for (suffix, s) in [(" SemiCondensed", DWRITE_FONT_STRETCH_SEMI_CONDENSED), (" Condensed", DWRITE_FONT_STRETCH_CONDENSED)] {
                if let Some(base) = family.strip_suffix(suffix) {
                    if !system_has(gfx, &wname) {
                        wname = base.encode_utf16().chain(std::iter::once(0)).collect();
                        stretch = s;
                    }
                    break;
                }
            }
        }
        let style = if italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
        let fmt = gfx
            .dw
            .CreateTextFormat(PCWSTR(wname.as_ptr()), coll, weight, style, stretch, size.max(1.0), windows::core::w!(""))
            .ok()?;
        if !wrap {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        self.formats.insert(key, fmt.clone());
        Some(fmt)
    }

    unsafe fn draw_text(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, f: &Frame, el: &Element, value: Option<f64>, op: f32) {
        let text = expand(&el.text, f.snap);
        if text.is_empty() {
            return;
        }
        let family = el.font.clone().unwrap_or_else(|| f.theme.font.clone());
        let wrap = el.w > 0.0;
        let Some(fmt) = self.text_format(gfx, &family, el.size, weight(&el.weight), el.italic, wrap) else { return };
        let big = 10000.0;
        let (left, right, align) = match el.align.as_str() {
            "center" => {
                if el.w > 0.0 { (el.x, el.x + el.w, DWRITE_TEXT_ALIGNMENT_CENTER) } else { (el.x - big, el.x + big, DWRITE_TEXT_ALIGNMENT_CENTER) }
            }
            "right" => {
                if el.w > 0.0 { (el.x, el.x + el.w, DWRITE_TEXT_ALIGNMENT_TRAILING) } else { (el.x - big, el.x, DWRITE_TEXT_ALIGNMENT_TRAILING) }
            }
            _ => (el.x, if el.w > 0.0 { el.x + el.w } else { el.x + big }, DWRITE_TEXT_ALIGNMENT_LEADING),
        };
        let (top, bottom, valign) = if el.h > 0.0 {
            let va = match el.valign.as_str() {
                "middle" | "center" => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                "bottom" => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
                _ => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            };
            (el.y, el.y + el.h, va)
        } else {
            (el.y, el.y + big, DWRITE_PARAGRAPH_ALIGNMENT_NEAR)
        };
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(valign);
        let w: Vec<u16> = text.encode_utf16().collect();
        if let Some(sc) = el.shadow.as_deref().and_then(parse_color) {
            let off = (el.size / 14.0).max(1.0);
            let r = D2D_RECT_F { left: left + off, top: top + off, right: right + off, bottom: bottom + off };
            rt.DrawText(&w, &fmt, &r, self.brush(sc, op), D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
        let c = threshold_color(el, value, color_or(&el.color, &f.theme.color));
        let r = D2D_RECT_F { left, top, right, bottom };
        rt.DrawText(&w, &fmt, &r, self.brush(c, op), D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
    }

    unsafe fn draw_bar(&mut self, rt: &ID2D1RenderTarget, el: &Element, s: Option<(&str, &std::collections::VecDeque<f32>)>, value: Option<f64>, op: f32) {
        let (min, max) = range(el, s);
        let v = value.unwrap_or(min);
        let frac = ((v - min) / (max - min)).clamp(0.0, 1.0) as f32;
        let r = rectf(el.x, el.y, el.w, el.h);
        let bg = color_or(&el.background, "#FFFFFF22");
        let fg = threshold_color(el, value, color_or(&el.color, "#00C8FF"));
        let vertical = el.direction == "up" || el.direction == "down";
        let portion = |r: D2D_RECT_F, a: f32, b: f32| -> D2D_RECT_F {
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            match el.direction.as_str() {
                "left" => D2D_RECT_F { left: r.right - w * b, right: r.right - w * a, ..r },
                "up" => D2D_RECT_F { top: r.bottom - h * b, bottom: r.bottom - h * a, ..r },
                "down" => D2D_RECT_F { top: r.top + h * a, bottom: r.top + h * b, ..r },
                _ => D2D_RECT_F { left: r.left + w * a, right: r.left + w * b, ..r },
            }
        };
        let grad = self.gradient(rt, el, &r, vertical, op);
        if el.segments > 0 {
            let n = el.segments as f32;
            let len = if vertical { el.h } else { el.w };
            let gap = el.gap.max(0.0) / len.max(1.0);
            let seg = (1.0 - gap * (n - 1.0)) / n;
            for i in 0..el.segments {
                let a = i as f32 * (seg + gap);
                let lit = frac >= a + seg * 0.5;
                let sr = portion(r, a, a + seg);
                if lit {
                    match &grad {
                        Some(g) => self.fill_with(rt, sr, el.radius, g),
                        None => self.rounded(rt, sr, el.radius, fg, op),
                    }
                } else {
                    self.rounded(rt, sr, el.radius, bg, op);
                }
            }
        } else {
            self.rounded(rt, r, el.radius, bg, op);
            if frac > 0.0 {
                let fr = portion(r, 0.0, frac);
                match &grad {
                    Some(g) => self.fill_with(rt, fr, el.radius, g),
                    None => self.rounded(rt, fr, el.radius, fg, op),
                }
            }
        }
        if let Some(sc) = el.stroke.as_deref().and_then(parse_color) {
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: el.radius, radiusY: el.radius };
            rt.DrawRoundedRectangle(&rr, self.brush(sc, op), el.stroke_width, None);
        }
    }

    unsafe fn gradient(&self, rt: &ID2D1RenderTarget, el: &Element, r: &D2D_RECT_F, vertical: bool, op: f32) -> Option<ID2D1LinearGradientBrush> {
        if el.gradient.len() < 2 {
            return None;
        }
        let n = el.gradient.len() - 1;
        let stops: Vec<D2D1_GRADIENT_STOP> = el
            .gradient
            .iter()
            .enumerate()
            .filter_map(|(i, c)| parse_color(c).map(|c| D2D1_GRADIENT_STOP { position: i as f32 / n as f32, color: col([c[0], c[1], c[2], c[3] * op]) }))
            .collect();
        let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
        let (a, b) = match el.direction.as_str() {
            "left" => (pt(r.right, r.top), pt(r.left, r.top)),
            "up" => (pt(r.left, r.bottom), pt(r.left, r.top)),
            "down" => (pt(r.left, r.top), pt(r.left, r.bottom)),
            _ if vertical => (pt(r.left, r.bottom), pt(r.left, r.top)),
            _ => (pt(r.left, r.top), pt(r.right, r.top)),
        };
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b };
        rt.CreateLinearGradientBrush(&props, None, &coll).ok()
    }

    unsafe fn fill_with(&self, rt: &ID2D1RenderTarget, r: D2D_RECT_F, radius: f32, b: &ID2D1LinearGradientBrush) {
        if radius > 0.0 {
            let rad = radius.min((r.right - r.left) / 2.0).min((r.bottom - r.top) / 2.0);
            rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, b);
        } else {
            rt.FillRectangle(&r, b);
        }
    }

    unsafe fn draw_graph(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, el: &Element, s: Option<(&str, &std::collections::VecDeque<f32>)>, op: f32) {
        let r = rectf(el.x, el.y, el.w, el.h);
        if let Some(bg) = el.background.as_deref().and_then(parse_color) {
            self.rounded(rt, r, el.radius, bg, op);
        }
        if let Some(gc) = el.grid.as_deref().and_then(parse_color) {
            for i in 1..4 {
                let y = el.y + el.h * i as f32 / 4.0;
                rt.DrawLine(pt(el.x, y), pt(el.x + el.w, y), self.brush(gc, op), 1.0, None);
            }
        }
        let Some((_, hist)) = s else { return };
        let n = (el.samples.max(2) as usize).min(hist.len());
        if n < 2 {
            return;
        }
        // While gliding, the newest sample is still coming in from the right and
        // the oldest one leaves by the left.
        let late = 1.0 - crate::sensors::graph_glide();
        let n = if late > 0.0 { (n + 1).min(hist.len()) } else { n };
        let data: Vec<f32> = hist.iter().skip(hist.len() - n).copied().collect();
        let (min, max) = range(el, s);
        let (min, max) = (min as f32, max as f32);
        let step = el.w / (el.samples.max(2) - 1) as f32;
        let x0 = el.x + el.w - step * ((n - 1) as f32 - late);
        let ys = |v: f32| el.y + el.h - ((v - min) / (max - min)).clamp(0.0, 1.0) * el.h;
        let points: Vec<D2D_POINT_2F> = data.iter().enumerate().map(|(i, &v)| pt(x0 + i as f32 * step, ys(v))).collect();

        let pad = el.thickness;
        if late > 0.0 {
            rt.PushAxisAlignedClip(&rectf(el.x, el.y - pad, el.w, el.h + pad * 2.0), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let line = color_or(&el.color, "#00C8FF");
        if let Some(fc) = el.fill.as_deref().and_then(parse_color) {
            if let Ok(path) = gfx.d2d.CreatePathGeometry() {
                if let Ok(sink) = path.Open() {
                    sink.BeginFigure(pt(points[0].X, el.y + el.h), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLines(&points);
                    sink.AddLine(pt(points[n - 1].X, el.y + el.h));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    rt.FillGeometry(&path, self.brush(fc, op), None);
                }
            }
        }
        if let Ok(path) = gfx.d2d.CreatePathGeometry() {
            if let Ok(sink) = path.Open() {
                sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLines(&points[1..]);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                rt.DrawGeometry(&path, self.brush(line, op), el.thickness.clamp(0.5, 20.0), &gfx.round);
            }
        }
        if late > 0.0 {
            rt.PopAxisAlignedClip();
        }
    }

    unsafe fn arc(&self, gfx: &Gfx, cx: f32, cy: f32, r: f32, from: f32, sweep: f32) -> Option<ID2D1PathGeometry> {
        let path = gfx.d2d.CreatePathGeometry().ok()?;
        let sink = path.Open().ok()?;
        sink.BeginFigure(polar(cx, cy, r, from), D2D1_FIGURE_BEGIN_HOLLOW);
        // Split into <=180° pieces so full circles work too.
        let steps = (sweep.abs() / 180.0).ceil().max(1.0) as i32;
        for i in 1..=steps {
            let a = from + sweep * i as f32 / steps as f32;
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: polar(cx, cy, r, a),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: if sweep >= 0.0 { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close().ok()?;
        Some(path)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_gauge(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, el: &Element, s: Option<(&str, &std::collections::VecDeque<f32>)>, value: Option<f64>, op: f32, m: &Matrix3x2) {
        let (min, max) = range(el, s);
        let frac = ((value.unwrap_or(min) - min) / (max - min)).clamp(0.0, 1.0) as f32;
        let (cx, cy) = (el.x + el.w / 2.0, el.y + el.h / 2.0);
        let th = el.thickness.max(1.0);
        let r = (el.w.min(el.h) / 2.0 - th / 2.0).max(1.0);
        let bg = color_or(&el.background, "#FFFFFF22");
        let ends = (!el.flat).then_some(&gfx.round);
        if el.segments == 0 && bg[3] > 0.0 {
            if let Some(p) = self.arc(gfx, cx, cy, r, el.start_angle, el.sweep) {
                rt.DrawGeometry(&p, self.brush(bg, op), th, ends);
            }
        }
        let fg = threshold_color(el, value, color_or(&el.color, "#00C8FF"));
        if el.segments > 0 {
            let n = el.segments as f32;
            let step = el.sweep / n;
            let gap = (el.gap.max(0.0) / r).to_degrees().min(step.abs() * 0.9) * step.signum();
            for i in 0..el.segments {
                let lit = frac >= (i as f32 + 0.5) / n;
                let c = match el.gradient.get(i as usize * el.gradient.len() / el.segments as usize).and_then(|c| parse_color(c)) {
                    Some(c) if lit => c,
                    _ if lit => fg,
                    _ => bg,
                };
                if c[3] > 0.0 {
                    if let Some(p) = self.arc(gfx, cx, cy, r, el.start_angle + step * i as f32 + gap / 2.0, step - gap) {
                        rt.DrawGeometry(&p, self.brush(c, op), th, None);
                    }
                }
            }
        } else if frac > 0.001 && fg[3] > 0.0 {
            if let Some(p) = self.arc(gfx, cx, cy, r, el.start_angle, el.sweep * frac) {
                rt.DrawGeometry(&p, self.brush(fg, op), th, ends);
            }
        }
        let angle = el.start_angle + el.sweep * frac;
        if let Some(nc) = el.needle.as_deref().and_then(parse_color) {
            let tip = polar(cx, cy, r, angle);
            rt.DrawLine(pt(cx, cy), tip, self.brush(nc, op), (th / 3.0).max(2.0), &gfx.round);
            rt.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: th / 2.0, radiusY: th / 2.0 }, self.brush(nc, op));
        }
        if !el.image.is_empty() {
            if let Some(b) = self.bitmap(gfx, rt, &el.image) {
                rt.SetTransform(&mul(&rotate(angle, cx, cy), m));
                rt.DrawBitmap(&b, Some(&rectf(el.x, el.y, el.w, el.h)), op, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                rt.SetTransform(m);
            }
        }
    }

    unsafe fn draw_error(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, tw: f32, err: &str) {
        let size = (tw / 50.0).clamp(11.0, 18.0);
        let Some(fmt) = self.text_format(gfx, "Consolas", size, DWRITE_FONT_WEIGHT_NORMAL, false, true) else { return };
        let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let w: Vec<u16> = err.encode_utf16().collect();
        let Ok(layout) = gfx.dw.CreateTextLayout(&w, &fmt, tw - 24.0, 10000.0) else { return };
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = layout.GetMetrics(&mut m);
        self.rounded(rt, rectf(4.0, 4.0, tw - 8.0, m.height + 16.0), 6.0, [0.6, 0.05, 0.05, 0.92], 1.0);
        rt.DrawTextLayout(pt(12.0, 12.0), &layout, self.brush([1.0; 4], 1.0), D2D1_DRAW_TEXT_OPTIONS_NONE);
    }

    unsafe fn bitmap(&mut self, gfx: &Gfx, rt: &ID2D1RenderTarget, file: &str) -> Option<ID2D1Bitmap> {
        let path = self.dir.join(file);
        if let Some(b) = self.bitmaps.get(&path) {
            return b.clone();
        }
        let b = load_bitmap(gfx, rt, &path);
        self.bitmaps.insert(path, b.clone());
        b
    }
}

unsafe fn save_png(gfx: &Gfx, bmp: &IWICBitmap, w: u32, h: u32, path: &Path) -> windows::core::Result<()> {
    let wpath = path.as_os_str().encode_wide_z();
    let stream = gfx.wic.CreateStream()?;
    stream.InitializeFromFilename(PCWSTR(wpath.as_ptr()), GENERIC_WRITE.0)?;
    let enc = gfx.wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
    let frame = frame.unwrap();
    frame.Initialize(None)?;
    frame.SetSize(w, h)?;
    let mut fmt = GUID_WICPixelFormat32bppPBGRA;
    frame.SetPixelFormat(&mut fmt)?;
    frame.WriteSource(bmp, std::ptr::null())?;
    frame.Commit()?;
    enc.Commit()?;
    Ok(())
}

/// Decodes a picture into BGRA pixels.
pub fn load_pixels(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    if !path.is_file() {
        return None;
    }
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let w: Vec<u16> = path.as_os_str().encode_wide_z();
        let dec = wic.CreateDecoderFromFilename(PCWSTR(w.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&dec.GetFrame(0).ok()?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h).ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        Some((w, h, px))
    }
}

/// Whether Windows has a font family with this exact name.
unsafe fn system_has(gfx: &Gfx, name: &[u16]) -> bool {
    let mut coll: Option<IDWriteFontCollection> = None;
    let (mut idx, mut exists) = (0u32, BOOL(0));
    gfx.dw.GetSystemFontCollection(&mut coll, false).is_ok()
        && coll.is_some_and(|c| c.FindFamilyName(PCWSTR(name.as_ptr()), &mut idx, &mut exists).is_ok())
        && exists.as_bool()
}

/// Value range for bars/graphs/gauges: explicit min/max, or a sensible
/// default per unit, or the history's peak for throughput sensors.
pub fn range(el: &Element, s: Option<(&str, &std::collections::VecDeque<f32>)>) -> (f64, f64) {
    let min = el.min.unwrap_or(0.0);
    let max = el.max.unwrap_or_else(|| match s {
        Some(("%", _)) | Some(("°C", _)) => 100.0,
        Some((_, h)) => {
            let n = (el.samples.max(2) as usize).min(h.len());
            let top = |skip: usize| h.iter().rev().skip(skip).take(n).fold(0f32, |a, &b| a.max(b)) as f64;
            // The scale glides too, instead of jumping with each new peak.
            let k = crate::sensors::graph_glide() as f64;
            let peak = if k < 1.0 && h.len() > 1 { top(1) + (top(0) - top(1)) * k } else { top(0) };
            (peak * 1.15).max(min + 1.0)
        }
        None => 100.0,
    });
    (min, if max > min { max } else { min + 1.0 })
}

unsafe fn load_bitmap(gfx: &Gfx, rt: &ID2D1RenderTarget, path: &Path) -> Option<ID2D1Bitmap> {
    let w: Vec<u16> = path.as_os_str().encode_wide_z();
    let dec = gfx.wic.CreateDecoderFromFilename(PCWSTR(w.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
    let frame = dec.GetFrame(0).ok()?;
    let conv = gfx.wic.CreateFormatConverter().ok()?;
    conv.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
    rt.CreateBitmapFromWicBitmap(&conv, None).ok()
}

trait WideZ {
    fn encode_wide_z(&self) -> Vec<u16>;
}
impl WideZ for std::ffi::OsStr {
    fn encode_wide_z(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}

/// Loads every .ttf/.otf in the theme folder into a private font collection.
fn load_fonts(gfx: &Gfx, dir: &Path) -> Option<IDWriteFontCollection> {
    let files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("ttf" | "otf" | "ttc")))
        .collect();
    if files.is_empty() {
        return None;
    }
    unsafe {
        let f5: IDWriteFactory5 = gfx.dw.cast().ok()?;
        let builder: IDWriteFontSetBuilder1 = f5.CreateFontSetBuilder().ok()?.cast().ok()?;
        for p in &files {
            let w = p.as_os_str().encode_wide_z();
            if let Ok(file) = f5.CreateFontFileReference(PCWSTR(w.as_ptr()), None) {
                let _ = builder.AddFontFile(&file);
            }
        }
        let set = builder.CreateFontSet().ok()?;
        let coll = f5.CreateFontCollectionFromFontSet(&set).ok()?;
        coll.cast().ok()
    }
}

/// Family names of the installed fonts, sorted.
pub fn system_fonts(gfx: &Gfx) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut coll = None;
        if gfx.dw.GetSystemFontCollection(&mut coll, false).is_err() {
            return out;
        }
        let Some(coll) = coll else { return out };
        for i in 0..coll.GetFontFamilyCount() {
            let Ok(fam) = coll.GetFontFamily(i) else { continue };
            let Ok(names) = fam.GetFamilyNames() else { continue };
            let (mut idx, mut exists) = (0u32, BOOL(0));
            let _ = names.FindLocaleName(windows::core::w!("en-us"), &mut idx, &mut exists);
            if !exists.as_bool() {
                idx = 0;
            }
            let len = names.GetStringLength(idx).unwrap_or(0);
            let mut buf = vec![0u16; len as usize + 1];
            if names.GetString(idx, &mut buf).is_ok() {
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
        }
    }
    out.sort_by_key(|s| s.to_lowercase());
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_map_back_to_the_theme() {
        let t = Theme { width: 1000.0, height: 500.0, ..Default::default() };
        let near = |a: (f32, f32), b: (f32, f32)| assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01, "{a:?} != {b:?}");
        // Same shape at half size; letterboxed; and on its side (both ways).
        near(window_to_theme(&t, 0, true, (500.0, 250.0), (100.0, 50.0)), (200.0, 100.0));
        near(window_to_theme(&t, 0, true, (1000.0, 700.0), (10.0, 100.0)), (10.0, 0.0));
        near(window_to_theme(&t, 0, false, (1000.0, 1000.0), (10.0, 100.0)), (10.0, 50.0));
        near(window_to_theme(&t, 90, true, (500.0, 1000.0), (500.0, 0.0)), (0.0, 0.0));
        near(window_to_theme(&t, 90, true, (500.0, 1000.0), (490.0, 30.0)), (30.0, 10.0));
        near(window_to_theme(&t, 180, true, (1000.0, 500.0), (990.0, 480.0)), (10.0, 20.0));
        near(window_to_theme(&t, 270, true, (500.0, 1000.0), (10.0, 970.0)), (30.0, 10.0));
    }
}
