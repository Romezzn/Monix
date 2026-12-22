//! Liquid glass: panels of refracting glass and vessels of moving fluid over
//! the live wallpaper. Direct2D still draws text and graphs, into a
//! transparent layer that is only repainted when readings change; everything
//! that moves is one pixel shader (`glass.hlsl`).

use crate::backdrop::Backdrop;
use crate::config::{self, parse_color, Element, Theme, Views};
use crate::render::Frame;
use std::path::Path;
use std::time::Instant;
use windows::core::{s, Interface, Result, PCSTR};
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_numerics::Matrix3x2;

const GLASSES: usize = 24;
const LIQUIDS: usize = 32;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Shape {
    rect: [f32; 4],
    par: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Scene {
    view: [f32; 4],
    m0: [f32; 4],
    m1: [f32; 4],
    bd: [f32; 4],
    cnt: [f32; 4],
    mel: [f32; 4],
    rip: [[f32; 4]; 4],
    glass: [Shape; GLASSES],
    liquid: [Shape; LIQUIDS],
}

/// Seconds a card takes to go and to come, and when the new ones start.
const LEAVE: f32 = 0.18;
const ENTER: f32 = 0.34;
const PAUSE: f32 = 0.14;
/// Seconds of a whole page change, and of new numbers.
const TURN: f32 = 0.5;
const REFRESH: f32 = 0.35;

/// A shape on its way to where the theme wants it. One that barely changes
/// follows springs; the others fade out in place before the new ones come in,
/// so cards never run into each other.
#[derive(Clone, Copy)]
struct Body {
    now: Shape,
    vel: [f32; 4],
    /// How fast a liquid is filling, in levels per second.
    pour: f32,
    goal: Shape,
    leaving: bool,
    /// How present it is, 0..1, and seconds left before it starts to appear.
    life: f32,
    wait: f32,
}

impl Body {
    fn at(goal: Shape) -> Body {
        Body { now: goal, vel: [0.0; 4], pour: 0.0, goal, leaving: false, life: 1.0, wait: 0.0 }
    }

    /// The shape to draw: it grows a touch while it appears.
    fn shown(&self, liquid: bool) -> Shape {
        let k = self.life * self.life * (3.0 - 2.0 * self.life);
        let size = if self.leaving { 0.97 + 0.03 * k } else { 0.94 + 0.06 * k };
        let mut s = self.now;
        s.rect[2] *= size;
        s.rect[3] *= size;
        if liquid {
            s.a[3] *= k;
        } else {
            s.par[3] *= k;
        }
        s
    }

    /// Advances `dt` seconds.
    fn step(&mut self, dt: f32) {
        if self.leaving {
            self.life = (self.life - dt / LEAVE).max(0.0);
        } else {
            let late = (dt - self.wait).max(0.0);
            self.wait = (self.wait - dt).max(0.0);
            self.life = (self.life + late / ENTER).min(1.0);
        }
        let steps = (dt / 0.008).ceil().max(1.0) as u32;
        let h = dt / steps as f32;
        for _ in 0..steps {
            for i in 0..4 {
                let f = (self.goal.rect[i] - self.now.rect[i]) * 130.0 - self.vel[i] * 17.0;
                self.vel[i] += f * h;
                self.now.rect[i] += self.vel[i] * h;
            }
        }
        for i in 2..4 {
            self.now.rect[i] = self.now.rect[i].max(0.0);
        }
        let k = 1.0 - (-dt * 7.0).exp();
        let ease = |a: &mut f32, b: f32| *a += (b - *a) * k;
        for i in 0..4 {
            ease(&mut self.now.a[i], self.goal.a[i]);
            ease(&mut self.now.b[i], self.goal.b[i]);
            ease(&mut self.now.par[i], self.goal.par[i]);
        }
        self.now.par[3] = self.goal.par[3];
    }

    /// Like `step`, for a liquid: it has weight. The level starts gently, never
    /// rushes and settles without bouncing, however sudden the change.
    fn step_liquid(&mut self, dt: f32) {
        const PULL: f32 = 1.8;
        const FASTEST: f32 = 0.25;
        let (mut level, clock) = (self.now.par[1], self.now.b[3]);
        let energy = self.now.par[2];
        self.step(dt);
        let steps = (dt / 0.008).ceil().max(1.0) as u32;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let pull = (self.goal.par[1] - level) * PULL * PULL - self.pour * 2.0 * PULL;
            self.pour = (self.pour + pull * h).clamp(-FASTEST, FASTEST);
            level += self.pour * h;
        }
        self.now.par[1] = level.clamp(0.0, 1.0);
        self.now.par[2] = energy + (self.goal.par[2] - energy) * (1.0 - (-dt * 0.8).exp());
        // Waves and bubbles run on their own clock. Multiplying the time by the
        // energy instead would make them race whenever the energy changes.
        self.now.b[3] = clock + self.now.par[2] * dt;
    }

    fn gone(&self) -> bool {
        self.leaving && self.life <= 0.0
    }
}

/// Points the bodies at a new list of shapes. The `first` ones just appear;
/// having none before is not enough, the last page may have had no liquids.
fn retarget(bodies: &mut Vec<Body>, goals: &[Shape], settle: bool, first: bool) {
    if settle {
        // Keep the levels moving, but never the layout.
        let old: Vec<Shape> = bodies.iter().map(|b| b.now).collect();
        *bodies = goals.iter().map(|g| Body::at(*g)).collect();
        for (b, o) in bodies.iter_mut().zip(old).filter(|(b, o)| b.goal.rect == o.rect) {
            b.now = o;
        }
        return;
    }
    let mut old = std::mem::take(bodies);
    let mut born = 0;
    for g in goals {
        // The same card, or nearly: it stays and just adapts.
        let near = old.iter().enumerate().map(|(i, b)| (i, alike(&b.goal.rect, &g.rect))).max_by(|a, b| a.1.total_cmp(&b.1)).filter(|n| n.1 > 0.6);
        let mut b = match near {
            Some((i, _)) => old.remove(i),
            None if first => Body::at(*g),
            None => {
                born += 1;
                Body { life: 0.0, wait: PAUSE + 0.03 * (born - 1).min(5) as f32, ..Body::at(*g) }
            }
        };
        b.goal = *g;
        b.leaving = false;
        bodies.push(b);
    }
    for mut b in old {
        b.leaving = true;
        if !b.gone() {
            bodies.push(b);
        }
    }
}

/// How much two rectangles (centre + half size) coincide, 0..1.
fn alike(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let side = |i: usize| ((a[i] + a[i + 2]).min(b[i] + b[i + 2]) - (a[i] - a[i + 2]).max(b[i] - b[i + 2])).max(0.0);
    let common = side(0) * side(1);
    common / (4.0 * (a[2] * a[3] + b[2] * b[3]) - common).max(1e-3)
}

/// Glass and fluid of the page on show, from the theme's elements.
fn shapes(f: &Frame) -> (Vec<Shape>, Vec<Shape>) {
    let none: &[Element] = &[];
    let page = f.pages.get(f.page).map_or(none, |p| p.elements.as_slice());
    let (mut glass, mut liquid) = (Vec::new(), Vec::new());
    for (key, list) in [(config::OVERLAY, f.theme.overlay.as_slice()), (f.page, page)] {
        for e in list.iter().filter(|e| config::shown(e, key, f.views)) {
            let rect = [e.x + e.w / 2.0, e.y + e.h / 2.0, e.w / 2.0, e.h / 2.0];
            let op = e.opacity.clamp(0.0, 1.0);
            let color = |s: &str| parse_color(s).unwrap_or([1.0; 4]);
            match e.kind.as_str() {
                "glass" if glass.len() < GLASSES => {
                    let tint = e.color.as_deref().map_or([0.04, 0.06, 0.12, 0.05], color);
                    glass.push(Shape { rect, par: [e.radius, e.blur.max(0.0), e.refraction, op], a: tint, b: [0.0; 4] });
                }
                "liquid" if liquid.len() < LIQUIDS => {
                    let s = f.snap.get(&e.sensor);
                    let v = s.and_then(|s| s.num());
                    let (min, max) = crate::render::range(e, s.map(|s| (s.unit, &s.hist)));
                    let level = v.map_or(0.0, |v| ((v - min) / (max - min)).clamp(0.0, 1.0) as f32);
                    let base = e.color.as_deref().map_or([0.2, 0.8, 1.0, 1.0], color);
                    let mut a = e.gradient.last().map_or(base, |c| color(c));
                    let mut b = e.gradient.first().map_or([base[0] * 0.35, base[1] * 0.35, base[2] * 0.55, 1.0], |c| color(c));
                    let hot = crate::render::threshold_color(e, v, [-1.0; 4]);
                    if hot[0] >= 0.0 {
                        a = hot;
                        b = [hot[0] * 0.55, hot[1] * 0.35, hot[2] * 0.45, 1.0];
                    }
                    a[3] = op;
                    let right = matches!(e.direction.as_str(), "right" | "left");
                    liquid.push(Shape { rect, par: [e.radius, level, 0.15 + level * 0.7, if right { 1.0 } else { 0.0 }], a, b });
                }
                _ => {}
            }
        }
    }
    (glass, liquid)
}

struct Layer {
    tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
}

pub struct Glass {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    smp: ID3D11SamplerState,
    cb: ID3D11Buffer,
    size: (u32, u32),
    swap: Option<IDXGISwapChain1>,
    /// Offscreen target and its readable copy (editor, snapshots).
    out: Option<(ID3D11Texture2D, ID3D11Texture2D)>,
    /// What Direct2D draws into, and its copies: new and old text.
    canvas: Option<(ID3D11Texture2D, ID2D1RenderTarget)>,
    layers: Vec<Layer>,
    faded: Instant,
    /// Page and card views on show.
    seen: (usize, Views),
    beat: u64,
    melt: f32,
    back: Backdrop,
    glasses: Vec<Body>,
    liquids: Vec<Body>,
    ripples: Vec<(f32, f32, Instant)>,
    start: Instant,
    last: Instant,
    still: bool,
}

impl Glass {
    pub fn new(still: bool) -> Result<Glass> {
        unsafe {
            let mut dev = None;
            let mut ctx = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let make = |kind, dev: &mut _, ctx: &mut _| D3D11CreateDevice(None, kind, HMODULE::default(), flags, Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(dev), None, Some(ctx));
            if make(D3D_DRIVER_TYPE_HARDWARE, &mut dev, &mut ctx).is_err() {
                make(D3D_DRIVER_TYPE_WARP, &mut dev, &mut ctx)?;
            }
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
            let src = include_str!("glass.hlsl");
            let compile = |entry: PCSTR, target: PCSTR| -> Result<ID3DBlob> {
                let (mut code, mut err) = (None, None);
                let r = D3DCompile(src.as_ptr() as _, src.len(), s!("glass.hlsl"), None, None::<&ID3DInclude>, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut err));
                if let (Err(_), Some(e)) = (&r, &err) {
                    let e: &ID3DBlob = e;
                    eprintln!("{}", String::from_utf8_lossy(std::slice::from_raw_parts(e.GetBufferPointer() as *const u8, e.GetBufferSize())));
                }
                r.map(|_| code.unwrap())
            };
            let bytes = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize());
            let (vb, pb) = (compile(s!("vs"), s!("vs_5_0"))?, compile(s!("ps"), s!("ps_5_0"))?);
            let (mut vs, mut ps, mut smp, mut cb) = (None, None, None, None);
            dev.CreateVertexShader(bytes(&vb), None, Some(&mut vs))?;
            dev.CreatePixelShader(bytes(&pb), None, Some(&mut ps))?;
            let mirror = D3D11_TEXTURE_ADDRESS_MIRROR;
            dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: mirror, AddressV: mirror, AddressW: mirror, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut smp))?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: std::mem::size_of::<Scene>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            dev.CreateBuffer(&desc, None, Some(&mut cb))?;
            let now = Instant::now();
            Ok(Glass {
                back: Backdrop::new(&dev, still),
                dev,
                ctx,
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                smp: smp.unwrap(),
                cb: cb.unwrap(),
                size: (0, 0),
                swap: None,
                out: None,
                canvas: None,
                layers: Vec::new(),
                faded: now,
                seen: Default::default(),
                beat: 0,
                melt: 0.0,
                glasses: Vec::new(),
                liquids: Vec::new(),
                ripples: Vec::new(),
                start: now,
                last: now,
                still,
            })
        }
    }

    pub fn ripple(&mut self, x: f32, y: f32) {
        self.ripples.retain(|r| r.2.elapsed().as_secs_f32() < 3.0);
        if self.ripples.len() >= 4 {
            self.ripples.remove(0);
        }
        self.ripples.push((x, y, Instant::now()));
    }

    unsafe fn texture(&self, w: u32, h: u32, bind: u32, mips: bool, read: bool) -> Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: if mips { 0 } else { 1 },
            ArraySize: 1,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: if read { D3D11_USAGE_STAGING } else { D3D11_USAGE_DEFAULT },
            BindFlags: bind,
            CPUAccessFlags: if read { D3D11_CPU_ACCESS_READ.0 as u32 } else { 0 },
            MiscFlags: if mips { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
        };
        let mut t = None;
        self.dev.CreateTexture2D(&desc, None, Some(&mut t))?;
        Ok(t.unwrap())
    }

    unsafe fn resize(&mut self, d2d: &ID2D1Factory, hwnd: Option<HWND>, w: u32, h: u32) -> Result<()> {
        if self.size == (w, h) && self.canvas.is_some() {
            return Ok(());
        }
        self.canvas = None;
        self.layers.clear();
        let both = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
        if let Some(hwnd) = hwnd {
            if let Some(s) = &self.swap {
                self.ctx.ClearState();
                s.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            } else {
                let dx: IDXGIDevice1 = self.dev.cast()?;
                let _ = dx.SetMaximumFrameLatency(1);
                let fac: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                };
                self.swap = Some(fac.CreateSwapChainForHwnd(&self.dev, hwnd, &desc, None, None)?);
                let _ = fac.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            }
        } else {
            self.out = Some((self.texture(w, h, D3D11_BIND_RENDER_TARGET.0 as u32, false, false)?, self.texture(w, h, 0, false, true)?));
        }
        let tex = self.texture(w, h, both, false, false)?;
        let surf: IDXGISurface = tex.cast()?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: FORMAT, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = d2d.CreateDxgiSurfaceRenderTarget(&surf, &props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        self.canvas = Some((tex, rt));
        for _ in 0..2 {
            let tex = self.texture(w, h, both, true, false)?;
            let mut srv = None;
            self.dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
            self.layers.push(Layer { tex, srv: srv.unwrap() });
        }
        self.size = (w, h);
        Ok(())
    }

    /// Target for the text layer; `None` when it still holds a valid drawing.
    pub fn begin(&mut self, d2d: &ID2D1Factory, hwnd: Option<HWND>, w: u32, h: u32, fresh: bool) -> Result<(Option<ID2D1RenderTarget>, bool)> {
        let new = self.size != (w, h) || self.canvas.is_none();
        unsafe { self.resize(d2d, hwnd, w, h)? };
        Ok(((new || fresh).then(|| self.canvas.as_ref().unwrap().1.clone()), new))
    }

    /// Shows the frame. `painted`: the text layer has just been redrawn.
    pub fn finish(&mut self, f: &Frame, base: &Matrix3x2, dir: &Path, screen: Option<RECT>, painted: bool) -> Result<()> {
        unsafe {
            let first = self.glasses.is_empty() && self.liquids.is_empty();
            if painted {
                let new = self.seen.0 != f.page || self.seen.1 != *f.views;
                // New numbers just cross-fade, once nothing else is melting.
                let numbers = self.beat != f.beat && self.faded.elapsed().as_secs_f32() >= TURN;
                if new || numbers {
                    // The old text goes before the new one comes.
                    self.layers.swap(0, 1);
                    self.seen = (f.page, f.views.clone());
                    self.beat = f.beat;
                    self.melt = if new { 1.0 } else { 0.0 };
                    self.faded = Instant::now();
                }
                self.ctx.CopySubresourceRegion(&self.layers[0].tex, 0, 0, 0, 0, &self.canvas.as_ref().unwrap().0, 0, None);
                self.ctx.GenerateMips(&self.layers[0].srv);
            }
            let dt = self.last.elapsed().as_secs_f32().min(0.1);
            self.last = Instant::now();
            let (g, l) = shapes(f);
            let offscreen = self.swap.is_none();
            retarget(&mut self.glasses, &g, offscreen, first);
            retarget(&mut self.liquids, &l, offscreen, first);
            for b in self.glasses.iter_mut() {
                b.step(dt);
            }
            for b in self.liquids.iter_mut() {
                b.step_liquid(dt);
            }
            self.back.update(&self.ctx, f.theme, dir, screen);

            let (w, h) = (self.size.0 as f32, self.size.1 as f32);
            let det = base.M11 * base.M22 - base.M12 * base.M21;
            let inv = [base.M22 / det, -base.M12 / det, -base.M21 / det, base.M11 / det];
            let org = [-(base.M31 * inv[0] + base.M32 * inv[2]), -(base.M31 * inv[1] + base.M32 * inv[3])];
            let t = if self.still { 7.3 } else { self.start.elapsed().as_secs_f32() };
            let fade = if first || self.still { 1.0 } else { (self.faded.elapsed().as_secs_f32() / if self.melt > 0.0 { TURN } else { REFRESH }).min(1.0) };
            let mut sc = Scene {
                view: [w, h, t, fade],
                m0: inv,
                m1: [org[0], org[1], f.theme.width, f.theme.height],
                bd: [if self.back.native() { 1.0 } else { 0.0 }, self.back.texels(f.theme, det.abs().sqrt()), f.theme.flow, 0.0],
                cnt: [self.glasses.len().min(GLASSES) as f32, self.liquids.len().min(LIQUIDS) as f32, -2.2 + 0.35 * (t * 0.23).sin(), 0.35 * f.theme.flow.min(2.0)],
                mel: [self.melt, 0.0, 0.0, 0.0],
                rip: [[0.0; 4]; 4],
                glass: [Shape::default(); GLASSES],
                liquid: [Shape::default(); LIQUIDS],
            };
            for (d, s) in sc.glass.iter_mut().zip(&self.glasses) {
                *d = s.shown(false);
            }
            for (d, s) in sc.liquid.iter_mut().zip(&self.liquids) {
                *d = s.shown(true);
            }
            for (d, r) in sc.rip.iter_mut().zip(&self.ripples) {
                let age = r.2.elapsed().as_secs_f32();
                *d = [r.0, r.1, age, if age < 3.0 { 1.0 } else { 0.0 }];
            }

            let target: ID3D11Texture2D = match (&self.swap, &self.out) {
                (Some(s), _) => s.GetBuffer(0)?,
                (_, Some(o)) => o.0.clone(),
                _ => return Ok(()),
            };
            let mut rtv = None;
            self.dev.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            let c = &self.ctx;
            c.UpdateSubresource(&self.cb, 0, None, &sc as *const Scene as _, 0, 0);
            c.OMSetRenderTargets(Some(&[rtv]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.smp.clone())]));
            c.PSSetShaderResources(0, Some(&[self.back.srv(), Some(self.layers[0].srv.clone()), Some(self.layers[1].srv.clone())]));
            c.Draw(3, 0);
            c.OMSetRenderTargets(None, None);
            c.PSSetShaderResources(0, Some(&[None, None, None]));
            if let Some(s) = &self.swap {
                // One frame every so many refreshes of a 60 Hz screen: an even beat.
                let every = (60.0 / f.theme.fps.clamp(5, 60) as f32).round().clamp(1.0, 4.0) as u32;
                s.Present(every, DXGI_PRESENT(0)).ok()?;
            }
            Ok(())
        }
    }

    /// The offscreen frame as RGBA.
    pub fn read(&self) -> Option<Vec<u8>> {
        let (src, dst) = self.out.as_ref()?;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        unsafe {
            self.ctx.CopyResource(dst, src);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(dst, 0, D3D11_MAP_READ, 0, Some(&mut m)).ok()?;
            let mut out = vec![0u8; w * h * 4];
            for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
                let s = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4);
                for (d, s) in row.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
                    d.copy_from_slice(&[s[2], s[1], s[0], 255]);
                }
            }
            self.ctx.Unmap(dst, 0);
            Some(out)
        }
    }

    /// Snapshots: gives the wallpaper a moment to arrive.
    pub fn wait_backdrop(&mut self, theme: &Theme, dir: &Path, screen: Option<RECT>) {
        let t = Instant::now();
        while !self.back.live() && t.elapsed().as_secs_f32() < 1.5 {
            self.back.update(&self.ctx, theme, dir, screen);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(x: f32, w: f32) -> Shape {
        Shape { rect: [x, 50.0, w, 20.0], par: [8.0, 0.5, 0.0, 1.0], ..Default::default() }
    }

    #[test]
    fn cards_take_turns() {
        let page = |v: &[(f32, f32)]| v.iter().map(|&(x, w)| shape(x, w)).collect::<Vec<_>>();
        let (one, two) = (page(&[(100.0, 90.0), (300.0, 90.0)]), page(&[(104.0, 92.0), (380.0, 40.0)]));
        let mut v = Vec::new();
        retarget(&mut v, &one, false, true);
        assert!(v.iter().all(|b| b.life == 1.0)); // the first layout just appears
        let mut ended = false;
        for _ in 0..60 {
            retarget(&mut v, &two, false, false);
            v.iter_mut().for_each(|b| b.step(1.0 / 60.0));
            assert_eq!(v[0].life, 1.0); // nearly the same card: it stays
            assert_eq!(v[1].now.rect, two[1].rect); // new cards never travel
            let old = v.iter().find(|b| b.leaving).map_or(0.0, |b| b.shown(false).par[3]);
            assert!(old.min(v[1].shown(false).par[3]) < 0.12, "both at once");
            ended |= v.len() == 2;
        }
        assert!(ended && v[1].life == 1.0 && (v[0].now.rect[0] - 104.0).abs() < 0.1);
        // Back before it finished: nothing is left over.
        retarget(&mut v, &one, false, false);
        v.iter_mut().for_each(|b| b.step(0.05));
        retarget(&mut v, &two, false, false);
        assert_eq!(v.iter().filter(|b| !b.leaving).count(), 2);
        // Coming from a page without any, they still wait their turn.
        let mut empty = Vec::new();
        retarget(&mut empty, &one, false, false);
        assert!(empty.iter().all(|b| b.life == 0.0 && b.wait > 0.0));
    }

    #[test]
    fn liquids_have_weight() {
        for dt in [1.0 / 60.0, 0.1] {
            let mut b = Body::at(Shape { par: [0.0, 0.1, 0.2, 0.0], ..Default::default() });
            b.goal.par = [0.0, 0.9, 0.8, 0.0];
            b.now.b[3] = 5000.0; // hours running
            let (mut t, mut half) = (0.0, 0.0);
            while t < 8.0 {
                let old = b.now;
                b.step_liquid(dt);
                t += dt;
                assert!((b.now.par[1] - old.par[1]) / dt <= 0.2501 && b.now.par[1] <= 0.901);
                assert!((b.now.b[3] - old.b[3]) / dt < 0.9); // the waves never race
                if half == 0.0 && b.now.par[1] > 0.5 {
                    half = t;
                }
            }
            assert!((1.5..2.6).contains(&half), "{half}");
            assert!((b.now.par[1] - 0.9).abs() < 0.01);
        }
    }

    #[test]
    fn slow_frames_stay_stable() {
        let mut b = Body::at(shape(0.0, 10.0));
        b.goal = shape(1000.0, 400.0);
        for _ in 0..40 {
            b.step(0.1);
            assert!(b.now.rect[0].is_finite() && b.now.rect[0] < 1200.0);
        }
        assert!((b.now.rect[0] - 1000.0).abs() < 1.0);
    }
}
