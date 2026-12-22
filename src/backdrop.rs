//! The wallpaper behind liquid glass themes, taken live from the desktop with
//! Windows.Graphics.Capture (all on the GPU: no copy ever reaches the CPU).
//!
//! If an animated wallpaper (Wallpaper Engine) runs on the panel's own screen,
//! or there is none, the glass shows exactly what is behind it. If it only
//! runs on another screen, the glass shows a part of that one, chosen so that
//! no desktop icon is in it.

use crate::config::Theme;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::{factory, w, Interface, Result, PCWSTR};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::BOOL;

struct Capture {
    desktop: HWND,
    /// Desktop size when the capture started.
    size: (i32, i32),
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// Newest frame. A still desktop sends no more, so it is kept.
    frame: Option<Direct3D11CaptureFrame>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.frame = None;
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

pub struct Backdrop {
    dev: ID3D11Device,
    cap: Option<Capture>,
    tex: Option<(ID3D11Texture2D, ID3D11ShaderResourceView, (u32, u32))>,
    /// Part of the desktop on show, and whether it is what lies behind the panel.
    crop: RECT,
    native: bool,
    icons: Arc<Mutex<Option<Vec<RECT>>>>,
    checked: Option<Instant>,
    asked: Option<Instant>,
    /// Picture used when there is no capture.
    file: Option<PathBuf>,
    live: bool,
    still: bool,
}

fn overlap(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Largest rectangle of that shape inside `area` without icons. When the
/// icons leave no decent room, the centre of the whole area.
fn clear_view(area: RECT, icons: &[RECT], aspect: f32) -> RECT {
    let (aw, ah) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
    let full = if aw / ah > aspect { (ah * aspect, ah) } else { (aw, aw / aspect) };
    let place = |x: f32, y: f32, w: f32, h: f32| RECT { left: area.left + x as i32, top: area.top + y as i32, right: area.left + (x + w) as i32, bottom: area.top + (y + h) as i32 };
    for s in 0..=26 {
        let k = 1.0 - s as f32 * 0.025;
        let (w, h) = (full.0 * k, full.1 * k);
        let mut best: Option<(f32, RECT)> = None;
        for i in 0..=24 {
            for j in 0..=12 {
                let (fx, fy) = (i as f32 / 24.0, j as f32 / 12.0);
                let r = place((aw - w) * fx, (ah - h) * fy, w, h);
                let off = (fx - 0.5).abs() + (fy - 0.5).abs();
                if best.is_none_or(|b| off < b.0) && !icons.iter().any(|q| overlap(q, &r)) {
                    best = Some((off, r));
                }
            }
        }
        if let Some((_, r)) = best {
            return r;
        }
    }
    place((aw - full.0) / 2.0, (ah - full.1) / 2.0, full.0, full.1)
}

/// Desktop icons, in desktop window coordinates.
fn read_icons() -> Result<Vec<RECT>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let mut hwnd = 0;
        let disp = shell.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let sp: IServiceProvider = disp.cast()?;
        let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser)?;
        let view: IFolderView = browser.QueryActiveShellView()?.cast()?;
        let mut gap = POINT::default();
        let _ = view.GetSpacing(&mut gap);
        let (w, h) = (gap.x.clamp(60, 400), gap.y.clamp(60, 400));
        let mut out = Vec::new();
        for i in 0..view.ItemCount(SVGIO_ALLVIEW)? {
            let id = view.Item(i)?;
            if let Ok(p) = view.GetItemPosition(id) {
                // Names can be wider than the icon: leave a margin around.
                out.push(RECT { left: p.x - w / 2, top: p.y - 12, right: p.x + w, bottom: p.y + h + 12 });
            }
            CoTaskMemFree(Some(id as _));
        }
        Ok(out)
    }
}

/// Visible Wallpaper Engine windows, in screen coordinates.
fn animated(desktop: HWND) -> Vec<RECT> {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let mut name = [0u16; 32];
        let n = GetClassNameW(h, &mut name) as usize;
        let mut r = RECT::default();
        if String::from_utf16_lossy(&name[..n]).starts_with("WPEDesktop") && IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && r.right - r.left > 100 {
            (*(lp.0 as *mut Vec<RECT>)).push(r);
        }
        BOOL(1)
    }
    let mut v: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(Some(desktop), Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

fn desktop() -> Option<(HWND, RECT)> {
    unsafe {
        let h = FindWindowW(w!("Progman"), PCWSTR::null()).ok()?;
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        Some((h, r))
    }
}

impl Backdrop {
    /// `still`: never capture, only the theme's picture (sample previews).
    pub fn new(dev: &ID3D11Device, still: bool) -> Backdrop {
        Backdrop { dev: dev.clone(), cap: None, tex: None, crop: RECT::default(), native: false, icons: Default::default(), checked: None, asked: None, file: None, live: false, still }
    }

    pub fn native(&self) -> bool {
        self.native && self.live
    }
    pub fn live(&self) -> bool {
        self.live
    }
    pub fn srv(&self) -> Option<ID3D11ShaderResourceView> {
        self.tex.as_ref().map(|t| t.1.clone())
    }
    /// Texels of the picture per theme unit.
    pub fn texels(&self, theme: &Theme, scale: f32) -> f32 {
        if self.native() { scale } else { self.tex.as_ref().map_or(1.0, |t| t.2 .0 as f32 / theme.width.max(1.0)) }
    }

    fn start(&self, hwnd: HWND, r: &RECT) -> Result<Capture> {
        unsafe {
            let dx: IDXGIDevice = self.dev.cast()?;
            let dev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dx)?.cast()?;
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(hwnd)?;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, SizeInt32 { Width: w, Height: h })?;
            let session = pool.CreateCaptureSession(&item)?;
            // Windows 10 can't hide the yellow border; there it surrounds the desktop.
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetIsCursorCaptureEnabled(false);
            session.StartCapture()?;
            Ok(Capture { desktop: hwnd, size: (w, h), pool, session, frame: None })
        }
    }

    /// Picks the part of the desktop to show; true if it changed.
    fn aim(&mut self, hwnd: HWND, desk: &RECT, theme: &Theme, screen: Option<RECT>) -> bool {
        let rel = |r: &RECT| RECT { left: (r.left - desk.left).max(0), top: (r.top - desk.top).max(0), right: (r.right - desk.left).min(desk.right - desk.left), bottom: (r.bottom - desk.top).min(desk.bottom - desk.top) };
        let moving = animated(hwnd);
        let far = moving.iter().find(|_| !moving.iter().any(|m| screen.is_some_and(|s| overlap(m, &s))));
        let (crop, native) = match (far, screen) {
            (Some(m), _) => {
                if self.asked.is_none_or(|t| t.elapsed().as_secs() > 60) {
                    // Explorer may be busy: ask it from another thread.
                    self.asked = Some(Instant::now());
                    let icons = self.icons.clone();
                    std::thread::spawn(move || {
                        if let Ok(v) = read_icons() {
                            *icons.lock().unwrap() = Some(v);
                        }
                    });
                }
                let area = rel(m);
                let icons = self.icons.lock().unwrap().clone().unwrap_or_default();
                (clear_view(area, &icons, theme.width.max(1.0) / theme.height.max(1.0)), false)
            }
            (None, Some(s)) => (rel(&s), true),
            (None, None) => (rel(desk), false),
        };
        let changed = crop != self.crop || native != self.native;
        (self.crop, self.native) = (crop, native);
        changed
    }

    fn make(&mut self, w: u32, h: u32) -> Result<()> {
        if self.tex.as_ref().is_some_and(|t| t.2 == (w, h)) {
            return Ok(());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 0,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        };
        let (mut t, mut s) = (None, None);
        unsafe {
            self.dev.CreateTexture2D(&desc, None, Some(&mut t))?;
            let t = t.unwrap();
            self.dev.CreateShaderResourceView(&t, None, Some(&mut s))?;
            self.tex = Some((t, s.unwrap(), (w, h)));
        }
        Ok(())
    }

    /// Takes the newest wallpaper frame, if any.
    pub fn update(&mut self, ctx: &ID3D11DeviceContext, theme: &Theme, dir: &Path, screen: Option<RECT>) {
        if theme.backdrop == "wallpaper" && !self.still {
            let mut moved = false;
            if self.checked.is_none_or(|t| t.elapsed().as_millis() > 2000 || self.asked.is_some_and(|a| a > t)) {
                self.checked = Some(Instant::now());
                match desktop() {
                    Some((h, r)) => {
                        // Explorer restarted or the screens changed.
                        if self.cap.as_ref().is_none_or(|c| c.desktop != h || c.size != (r.right - r.left, r.bottom - r.top)) {
                            self.cap = None;
                            self.cap = self.start(h, &r).ok();
                        }
                        moved = self.aim(h, &r, theme, screen);
                    }
                    None => self.cap = None,
                }
            }
            let mut fresh = false;
            if let Some(c) = &mut self.cap {
                while let Ok(f) = c.pool.TryGetNextFrame() {
                    c.frame = Some(f);
                    fresh = true;
                }
            }
            if fresh || moved {
                if let Ok(true) = self.take(ctx) {
                    self.live = true;
                }
            }
            if self.live && self.cap.is_some() {
                self.file = None;
                return;
            }
        }
        self.live = false;
        let path = dir.join(&theme.background_image);
        if self.file.as_ref() != Some(&path) {
            let _ = self.picture(ctx, theme, &path);
            self.file = Some(path);
        }
    }

    fn take(&mut self, ctx: &ID3D11DeviceContext) -> Result<bool> {
        let r = self.crop;
        if r.right <= r.left || r.bottom <= r.top {
            return Ok(false);
        }
        self.make((r.right - r.left) as u32, (r.bottom - r.top) as u32)?;
        let (Some(f), Some((dst, srv, _))) = (self.cap.as_ref().and_then(|c| c.frame.as_ref()), &self.tex) else { return Ok(false) };
        unsafe {
            let a: IDirect3DDxgiInterfaceAccess = f.Surface()?.cast()?;
            let src: ID3D11Texture2D = a.GetInterface()?;
            let b = D3D11_BOX { left: r.left as u32, top: r.top as u32, front: 0, right: r.right as u32, bottom: r.bottom as u32, back: 1 };
            ctx.CopySubresourceRegion(dst, 0, 0, 0, 0, &src, 0, Some(&b));
            ctx.GenerateMips(srv);
        }
        Ok(true)
    }

    /// The theme's own picture, or its background colour.
    fn picture(&mut self, ctx: &ID3D11DeviceContext, theme: &Theme, path: &Path) -> Result<()> {
        let (w, h, px) = crate::render::load_pixels(path).unwrap_or_else(|| {
            let c = crate::config::parse_color(&theme.background).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            (4, 4, [c[2], c[1], c[0], 1.0].map(|v| (v * 255.0) as u8).repeat(16))
        });
        self.make(w, h)?;
        let (t, srv, _) = self.tex.as_ref().unwrap();
        unsafe {
            ctx.UpdateSubresource(t, 0, None, px.as_ptr() as _, w * 4, 0);
            ctx.GenerateMips(srv);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_avoids_icons() {
        let area = RECT { left: 1920, top: 0, right: 5360, bottom: 1440 };
        let icon = |x: i32, y: i32| RECT { left: x, top: y, right: x + 110, bottom: y + 120 };
        let icons = [icon(1920, 100), icon(1930, 480), icon(3560, 230), icon(3560, 700), icon(3180, 1270), icon(3750, 1270)];
        let r = clear_view(area, &icons, 1024.0 / 600.0);
        assert!(!icons.iter().any(|i| overlap(i, &r)), "{r:?}");
        assert!(r.left >= area.left && r.right <= area.right && r.bottom <= area.bottom);
        assert!(r.right - r.left > 1300, "{r:?}");
        // No icons: all the height. Icons everywhere: still a full view.
        assert!(clear_view(area, &[], 1024.0 / 600.0).bottom >= 1438);
        let all: Vec<RECT> = (0..40).flat_map(|i| (0..14).map(move |j| icon(1920 + i * 100, j * 110))).collect();
        assert!(clear_view(area, &all, 1024.0 / 600.0).bottom >= 1438);
    }
}
