//! Panels (one borderless window per configured screen), page rotation,
//! hot reload of config/themes and the tray icon.

use crate::i18n::{tr, trf};
use crate::config::{self, Config, Page, PanelCfg, Theme, Views};
use crate::monitors;
use crate::render::{self, Frame, Gfx, Renderer};
use crate::sensors::{self, Shared};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, ScreenToClient, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_SENSORS: u32 = WM_APP + 1;
const WM_RENDER: u32 = WM_APP + 2;
const WM_NEXT: u32 = WM_APP + 3;
const WM_PREV: u32 = WM_APP + 4;
/// A swipe or drag on a panel: wParam = window, lParam = packed (dx, dy) in pixels.
const WM_SWIPE: u32 = WM_APP + 20;
/// A tap or click: wParam = window, lParam = packed client position.
const WM_TAP: u32 = WM_APP + 21;
const WM_POINTERDOWN: u32 = 0x0246;
const WM_POINTERUP: u32 = 0x0247;

/// Where the current press on a panel started (screen pixels) and when.
struct Press {
    x: i32,
    y: i32,
    at: Instant,
}
static PRESS: std::sync::Mutex<Option<Press>> = std::sync::Mutex::new(None);
const WM_CMD: u32 = WM_APP + 5;
const WM_TRAY: u32 = WM_APP + 6;
const WM_RELAYOUT: u32 = WM_APP + 7;

const CMD_NEXT: usize = 1;
const CMD_PAUSE: usize = 2;
const CMD_RELOAD: usize = 3;
const CMD_FOLDER: usize = 4;
const CMD_SENSORS: usize = 5;
const CMD_CONFIG: usize = 6;
const CMD_AUTOSTART: usize = 7;
const CMD_EDITOR: usize = 8;
const CMD_ADMIN: usize = 9;
const CMD_EXIT: usize = 99;

static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

fn post(msg: u32, wp: usize, lp: isize) {
    unsafe {
        let _ = PostThreadMessageW(MAIN_THREAD.load(Ordering::Relaxed), msg, WPARAM(wp), LPARAM(lp));
    }
}

struct Panel {
    cfg: PanelCfg,
    hwnd: HWND,
    theme: Theme,
    pages: Vec<Page>,
    dir: PathBuf,
    stamp: Option<SystemTime>,
    error: Option<String>,
    page: usize,
    since: Instant,
    transition: Option<(usize, Instant)>,
    /// Views chosen on interactive cards.
    views: Views,
    r: Renderer,
    /// Theme kind the window was made for: both can't share one.
    glass: bool,
}

impl Panel {
    fn load_theme(&mut self, gfx: &Gfx, root: &Path) {
        self.dir = root.join("themes").join(&self.cfg.theme);
        self.stamp = config::dir_mtime(&self.dir);
        match config::load_json::<Theme>(&self.dir.join("theme.json")) {
            Ok(t) => {
                self.theme = t;
                self.error = None;
            }
            Err(e) => {
                // Keep showing the last good theme, with the error on top.
                self.error = Some(trf("Theme error: {}", &[&e]));
            }
        }
        self.pages = self.theme.page_list();
        if self.page >= self.pages.len() {
            self.page = 0;
        }
        config::prune_views(&mut self.views, &self.theme.overlay, &self.pages);
        self.r.set_theme_dir(gfx, &self.dir);
    }

    /// Tap at a window position: an interactive card shows its next view;
    /// anywhere else goes to the next page.
    fn tap(&mut self, gfx: &Gfx, snap: &Shared, x: f32, y: f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let size = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
        let (tx, ty) = render::window_to_theme(&self.theme, self.cfg.rotation, self.cfg.fit != "stretch", size, (x, y));
        self.r.ripple(tx, ty);
        let card = {
            let snap = snap.read().unwrap();
            let none: &[config::Element] = &[];
            let page = self.pages.get(self.page).map_or(none, |p| p.elements.as_slice());
            // The overlay is drawn on top, so it goes first.
            [(config::OVERLAY, self.theme.overlay.as_slice()), (self.page, page)].into_iter().find_map(|(key, list)| {
                list.iter()
                    .rev()
                    .filter(|e| config::view_count(list, &e.group) > 1 && config::shown(e, key, &self.views))
                    .find(|e| {
                        let b = self.r.element_bounds(gfx, &self.theme, e, &snap);
                        tx >= b[0] && tx <= b[0] + b[2] && ty >= b[1] && ty <= b[1] + b[3]
                    })
                    .map(|e| (key, e.group.clone(), config::view_count(list, &e.group)))
            })
        };
        match card {
            Some((key, name, n)) => {
                let next = config::current_view(&self.views, key, &name) % n + 1;
                self.views.entry(key).or_default().insert(name, next);
                // Give the reader a full turn before the page rotates away.
                self.since = Instant::now();
            }
            None => self.go(1),
        }
    }

    fn duration(&self) -> f32 {
        self.pages.get(self.page).and_then(|p| p.duration).unwrap_or(self.theme.page_duration).max(1.0)
    }

    fn go(&mut self, delta: i32) {
        let n = self.pages.len();
        if n < 2 {
            return;
        }
        let next = (self.page as i32 + delta).rem_euclid(n as i32) as usize;
        // Liquid glass pours one page into the next by itself.
        let animated = !self.theme.is_glass() && self.theme.transition != "none" && self.theme.transition_ms > 0;
        self.transition = animated.then(|| (self.page, Instant::now()));
        self.page = next;
        self.since = Instant::now();
    }

    /// Progress of the running transition, clearing it when finished.
    fn transition_progress(&mut self) -> Option<(usize, f32)> {
        let (from, start) = self.transition?;
        let t = start.elapsed().as_secs_f32() * 1000.0 / self.theme.transition_ms.max(1) as f32;
        if t >= 1.0 {
            self.transition = None;
            return None;
        }
        // Ease in-out cubic.
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
        Some((from, e))
    }

    fn render(&mut self, gfx: &Gfx, snap: &Shared, fresh: bool) {
        let transition = self.transition_progress();
        let snap = snap.read().unwrap();
        let mut fresh = fresh;
        let mut shown = 0;
        if self.glass {
            // Numbers glide to each new reading and graphs never stop moving.
            let age = snap.at.map_or(9.0, |t| t.elapsed().as_secs_f32());
            let every = snap.every.clamp(0.1, 5.0);
            let ease = 1.0 - (1.0 - (age / (every * 0.8)).min(1.0)).powi(3);
            sensors::set_glide(ease, (age / every).min(1.0));
            let beat = (self.theme.number_seconds / every).round().clamp(1.0, 60.0) as usize;
            sensors::set_hold(beat, snap.tick);
            shown = snap.tick / beat as u64;
            let graphs = |l: &[config::Element]| l.iter().any(|e| e.kind == "graph");
            fresh |= age < every || graphs(&self.theme.overlay) || self.pages.get(self.page).is_some_and(|p| graphs(&p.elements));
        }
        let frame = Frame {
            theme: &self.theme,
            pages: &self.pages,
            page: self.page,
            transition,
            rotation: self.cfg.rotation,
            contain: self.cfg.fit != "stretch",
            snap: &snap,
            views: &self.views,
            error: self.error.as_deref(),
            fresh,
            beat: shown,
        };
        self.r.draw(gfx, self.hwnd, &frame);
        sensors::set_glide(1.0, 1.0);
        sensors::set_hold(1, 0);
    }
}

pub struct App {
    gfx: Gfx,
    root: PathBuf,
    cfg: Config,
    cfg_stamp: Option<SystemTime>,
    cfg_error: Option<String>,
    panels: Vec<Panel>,
    snap: Shared,
    interval: Arc<AtomicU64>,
    msg_hwnd: HWND,
    anim_timer: usize,
    /// Keeps liquid glass moving, and its interval.
    glass_timer: (usize, u32),
}

fn config_path(root: &Path) -> PathBuf {
    root.join("monix.json")
}

impl App {
    pub fn run() -> windows::core::Result<()> {
        MAIN_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
        let root = config::root_dir();
        let cfg_path = config_path(&root);
        if !cfg_path.exists() {
            let first = Config::default();
            let _ = std::fs::write(&cfg_path, serde_json::to_string_pretty(&first).unwrap());
        }
        let (cfg, cfg_error) = match config::load_json::<Config>(&cfg_path) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(trf("Config error: {}", &[&e]))),
        };
        let interval = Arc::new(AtomicU64::new(cfg.update_ms));
        sensors::fps::ENABLED.store(true, Ordering::Relaxed);
        let snap = sensors::start(interval.clone(), || post(WM_SENSORS, 0, 0));

        register_classes();
        let hinst = unsafe { GetModuleHandleW(None)? };
        let msg_hwnd = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("MonixMsg"), w!("Monix"), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(hinst.into()), None)?
        };
        TASKBAR_CREATED.store(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }, Ordering::Relaxed);
        add_tray(msg_hwnd);

        let mut app = App {
            gfx: Gfx::new()?,
            cfg_stamp: config::mtime(&cfg_path),
            root,
            cfg,
            cfg_error,
            panels: Vec::new(),
            snap,
            interval,
            msg_hwnd,
            anim_timer: 0,
            glass_timer: (0, 0),
        };
        app.build_panels();
        unsafe {
            SetTimer(None, 0, 1000, None);
        }

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            if msg.hwnd.is_invalid() {
                match msg.message {
                    // Liquid glass picks the readings up by itself, on its own beat.
                    WM_SENSORS => app.render_all(false),
                    WM_RENDER => app.render_all(true),
                    WM_TIMER if msg.wParam.0 == app.anim_timer && app.anim_timer != 0 => app.animate(),
                    WM_TIMER if msg.wParam.0 == app.glass_timer.0 && app.glass_timer.0 != 0 => app.flow(),
                    WM_TIMER => app.second(),
                    WM_NEXT | WM_PREV => {
                        let d = if msg.message == WM_NEXT { 1 } else { -1 };
                        for p in app.panels.iter_mut().filter(|p| msg.wParam.0 == 0 || p.hwnd.0 as usize == msg.wParam.0) {
                            p.go(d);
                        }
                        app.start_anim();
                        app.render_all(true);
                    }
                    WM_SWIPE => {
                        let (sx, sy) = ((msg.lParam.0 & 0xFFFF) as u16 as i16 as f32, ((msg.lParam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                        for p in app.panels.iter_mut().filter(|p| p.hwnd.0 as usize == msg.wParam.0) {
                            // Into the theme's own directions when the screen is mounted sideways.
                            let r = (p.cfg.rotation as f32).to_radians();
                            let (cx, cy) = (sx * r.cos() + sy * r.sin(), -sx * r.sin() + sy * r.cos());
                            // Swipe left/up = next page, right/down = previous.
                            let d = if cx.abs() >= cy.abs() {
                                if cx < 0.0 { 1 } else { -1 }
                            } else if cy < 0.0 {
                                1
                            } else {
                                -1
                            };
                            p.go(d);
                        }
                        app.start_anim();
                        app.render_all(true);
                    }
                    WM_TAP => {
                        let (x, y) = ((msg.lParam.0 & 0xFFFF) as u16 as i16 as f32, ((msg.lParam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                        for p in app.panels.iter_mut().filter(|p| p.hwnd.0 as usize == msg.wParam.0) {
                            p.tap(&app.gfx, &app.snap, x, y);
                        }
                        app.start_anim();
                        app.render_all(true);
                    }
                    WM_RELAYOUT => app.build_panels(),
                    WM_CMD => {
                        if !app.command(msg.wParam.0) {
                            break;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        remove_tray(app.msg_hwnd);
        sensors::fps::stop();
        Ok(())
    }

    fn build_panels(&mut self) {
        for p in self.panels.drain(..) {
            unsafe {
                let _ = DestroyWindow(p.hwnd);
            }
        }
        let mons = monitors::list();
        let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        for cfg in self.cfg.panels.clone().into_iter().filter(|p| p.enabled) {
            let mut error = self.cfg_error.clone();
            let (mx, my, mw, mh) = match monitors::pick(&mons, &cfg.monitor) {
                Some(m) => (m.x, m.y, m.w, m.h),
                None => {
                    error = Some(trf("Monitor \"{}\" not found. Showing a window on the primary screen.", &[&cfg.monitor]));
                    (100, 100, 800, 480)
                }
            };
            let w = cfg.width.unwrap_or(mw - cfg.x).max(16);
            let h = cfg.height.unwrap_or(mh - cfg.y).max(16);
            let ex = WS_EX_TOOLWINDOW | if cfg.topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
            let title: Vec<u16> = format!("Monix - {}", cfg.theme).encode_utf16().chain(Some(0)).collect();
            let hwnd = unsafe {
                CreateWindowExW(ex, w!("MonixPanel"), PCWSTR(title.as_ptr()), WS_POPUP | WS_VISIBLE, mx + cfg.x, my + cfg.y, w, h, None, None, Some(hinst.into()), None)
            };
            let Ok(hwnd) = hwnd else { continue };
            let mut p = Panel {
                cfg,
                hwnd,
                theme: Theme::default(),
                pages: Vec::new(),
                dir: PathBuf::new(),
                stamp: None,
                error: None,
                page: 0,
                since: Instant::now(),
                transition: None,
                views: Views::new(),
                r: Renderer::new(self.cfg.renderer == "gpu"),
                glass: false,
            };
            p.r.screen = Some(RECT { left: mx + p.cfg.x, top: my + p.cfg.y, right: mx + p.cfg.x + w, bottom: my + p.cfg.y + h });
            p.load_theme(&self.gfx, &self.root);
            p.glass = p.theme.is_glass();
            if p.error.is_none() {
                p.error = error;
            }
            self.panels.push(p);
        }
        self.render_all(true);
        self.start_flow();
    }

    /// Runs the liquid glass timer only while some panel needs it.
    fn start_flow(&mut self) {
        let fps = self.panels.iter().filter(|p| p.glass).map(|p| p.theme.fps.clamp(5, 60)).max();
        // Presenting waits for the screen and sets the beat; the timer only has
        // to come back in time. Windows timers tick every 15.6 ms.
        let ms = fps.map_or(0, |f| (1000 / f).saturating_sub(16).max(10));
        if ms != self.glass_timer.1 {
            unsafe {
                if self.glass_timer.0 != 0 {
                    let _ = KillTimer(None, self.glass_timer.0);
                }
                self.glass_timer = (if ms > 0 { SetTimer(None, 0, ms, None) } else { 0 }, ms);
            }
        }
    }

    fn flow(&mut self) {
        for p in self.panels.iter_mut().filter(|p| p.glass) {
            p.render(&self.gfx, &self.snap, false);
        }
    }

    fn render_all(&mut self, force: bool) {
        // While a transition animates, the animation timer drives frames.
        if !force && self.anim_timer != 0 {
            return;
        }
        for p in self.panels.iter_mut().filter(|p| force || !p.glass) {
            p.render(&self.gfx, &self.snap, true);
        }
    }

    fn start_anim(&mut self) {
        if self.anim_timer == 0 && self.panels.iter().any(|p| p.transition.is_some()) {
            self.anim_timer = unsafe { SetTimer(None, 0, 15, None) };
        }
    }

    fn animate(&mut self) {
        for p in self.panels.iter_mut().filter(|p| p.transition.is_some()) {
            p.render(&self.gfx, &self.snap, true);
        }
        if self.panels.iter().all(|p| p.transition.is_none()) {
            unsafe {
                let _ = KillTimer(None, self.anim_timer);
            }
            self.anim_timer = 0;
        }
    }

    /// Once per second: page rotation and hot reload.
    fn second(&mut self) {
        let cfg_path = config_path(&self.root);
        let stamp = config::mtime(&cfg_path);
        if stamp != self.cfg_stamp {
            self.cfg_stamp = stamp;
            match config::load_json::<Config>(&cfg_path) {
                Ok(c) => {
                    crate::i18n::set(&c.language);
                    self.cfg = c;
                    self.cfg_error = None;
                }
                Err(e) => self.cfg_error = Some(trf("Config error: {}", &[&e])),
            }
            self.interval.store(self.cfg.update_ms, Ordering::Relaxed);
            self.build_panels();
            return;
        }
        let (mut changed, mut rebuild) = (false, false);
        for p in self.panels.iter_mut() {
            if config::dir_mtime(&p.dir) != p.stamp {
                p.load_theme(&self.gfx, &self.root);
                changed = true;
                rebuild |= p.glass != p.theme.is_glass();
            }
            if !PAUSED.load(Ordering::Relaxed) && p.cfg.page_change != "manual" && p.pages.len() > 1 && p.since.elapsed().as_secs_f32() >= p.duration() {
                p.go(1);
                changed = true;
            }
        }
        if rebuild {
            self.build_panels();
            return;
        }
        if changed {
            self.start_flow();
            self.start_anim();
            self.render_all(true);
        }
    }

    /// Returns false to quit.
    fn command(&mut self, id: usize) -> bool {
        match id {
            CMD_NEXT => post(WM_NEXT, 0, 0),
            CMD_PAUSE => {
                PAUSED.fetch_xor(true, Ordering::Relaxed);
            }
            CMD_RELOAD => {
                self.cfg_stamp = None;
                self.second();
            }
            CMD_FOLDER => open(&self.root.join("themes")),
            CMD_CONFIG => open(&config_path(&self.root)),
            CMD_SENSORS => {
                let path = self.root.join("sensors.txt");
                let _ = std::fs::write(&path, sensor_report(&self.snap));
                open(&path);
            }
            CMD_AUTOSTART => set_autostart(!autostart()),
            CMD_ADMIN => {
                if restart_elevated() {
                    return false;
                }
            }
            CMD_EDITOR => {
                let theme = self.cfg.panels.first().map(|p| p.theme.clone()).unwrap_or_default();
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--edit").arg(theme).spawn();
                }
            }
            CMD_EXIT => return false,
            _ => {}
        }
        true
    }
}

/// Renders a theme page to a PNG using live sensors (`--snapshot`).
/// `view` picks the view shown by every interactive card.
pub fn snapshot(theme: &str, out: &Path, page: usize, view: u32) -> Result<(), String> {
    let root = config::root_dir();
    let dir = root.join("themes").join(theme);
    let t: Theme = config::load_json(&dir.join("theme.json"))?;
    let interval = Arc::new(AtomicU64::new(500));
    let snap = sensors::start(interval, || {});
    // Let rates and graphs collect a few samples first.
    std::thread::sleep(std::time::Duration::from_millis(3000));
    let gfx = Gfx::new().map_err(|e| e.to_string())?;
    let mut r = Renderer::new(false);
    r.set_theme_dir(&gfx, &dir);
    let pages = t.page_list();
    let mut s = snap.read().unwrap().clone();
    if let Some(f) = std::env::var_os("MONIX_SAMPLE") {
        s.sample(&config::load_json(Path::new(&f))?);
    }
    let mut views = Views::new();
    for (key, list) in std::iter::once((config::OVERLAY, &t.overlay)).chain(pages.iter().map(|p| &p.elements).enumerate()) {
        for e in list.iter().filter(|e| view > 1 && view <= config::view_count(list, &e.group)) {
            views.entry(key).or_default().insert(e.group.clone(), view);
        }
    }
    let frame = Frame {
        theme: &t,
        pages: &pages,
        page: page.min(pages.len().saturating_sub(1)),
        transition: None,
        rotation: 0,
        contain: true,
        snap: &s,
        views: &views,
        error: None,
        fresh: true,
        beat: 0,
    };
    r.draw_to_png(&gfx, &frame, t.width as u32, t.height as u32, out).map_err(|e| e.to_string())
}

/// Text listing of every sensor: id, current value and description.
pub fn sensor_report(snap: &Shared) -> String {
    let s = snap.read().unwrap();
    let mut out = format!("{}\n", tr("# Monix sensors. Use the id in themes, e.g. \"text\": \"{cpu.load}\" or \"sensor\": \"gpu0.temp\"."));
    let mut group = String::new();
    for x in &s.list {
        if x.group != group {
            group = x.group.clone();
            out.push_str(&format!("\n## {group}\n"));
        }
        out.push_str(&format!("{:<36} {:<18} {}\n", x.id, x.format(&Default::default()), x.name));
    }
    out
}

fn open(path: &Path) {
    let w: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(w.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

fn autostart() -> bool {
    task_exists() || unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Monix"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}

/// Relaunches Monix elevated (UAC prompt). The new process waits for this one to exit.
fn restart_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let w: Vec<u16> = exe.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    let r = unsafe { ShellExecuteW(None, w!("runas"), PCWSTR(w.as_ptr()), w!("--after-restart"), None, SW_SHOWNORMAL) };
    r.0 as isize > 32
}

fn schtasks(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("schtasks").args(args).creation_flags(0x0800_0000).output().map(|o| o.status.success()).unwrap_or(false)
}

fn task_exists() -> bool {
    schtasks(&["/Query", "/TN", "Monix"])
}

/// Starts the logon task now, if it runs this very program.
pub fn run_task() -> bool {
    use std::os::windows::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return false };
    let Ok(out) = std::process::Command::new("schtasks").args(["/Query", "/TN", "Monix", "/XML"]).creation_flags(0x0800_0000).output() else { return false };
    let xml = String::from_utf8_lossy(&out.stdout).to_lowercase();
    out.status.success() && xml.contains(&format!("<command>{}</command>", task_path(&exe)).to_lowercase()) && schtasks(&["/Run", "/TN", "Monix"])
}

fn task_path(exe: &Path) -> String {
    exe.display().to_string().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Logon task with highest privileges: an elevated Monix (needed for PawnIO)
/// can't start from the Run key without a UAC prompt.
fn create_task() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
    let dir = exe.parent().map(|p| p.display().to_string()).unwrap_or_default();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Monix sensor panel</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT10S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command><WorkingDirectory>{}</WorkingDirectory></Exec></Actions>
</Task>"#,
        esc(&exe.display().to_string()),
        esc(&dir),
        user = esc(&user),
    );
    let path = std::env::temp_dir().join("monix-task.xml");
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    if std::fs::write(&path, bytes).is_err() {
        return false;
    }
    let ok = schtasks(&["/Create", "/F", "/TN", "Monix", "/XML", &path.to_string_lossy()]);
    let _ = std::fs::remove_file(path);
    ok
}

fn set_autostart(on: bool) {
    let elevated = sensors::pawnio::is_elevated();
    if !on && task_exists() {
        schtasks(&["/Delete", "/F", "/TN", "Monix"]);
    }
    // Elevated: use the logon task and drop the plain Run entry.
    let use_task = on && elevated && create_task();
    let run_entry = on && !use_task;
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_SET_VALUE, &mut key).is_err() {
            return;
        }
        if run_entry {
            let exe = std::env::current_exe().unwrap_or_default();
            let v: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain(Some(0)).collect();
            let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
            let _ = RegSetValueExW(key, w!("Monix"), None, REG_SZ, Some(bytes));
        } else {
            let _ = RegDeleteValueW(key, w!("Monix"));
        }
        let _ = RegCloseKey(key);
    }
}

fn register_classes() {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let icon = LoadIconW(Some(hinst.into()), PCWSTR(1 as _)).unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());
        for (name, proc) in [
            (w!("MonixPanel"), Some(panel_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT)), (w!("MonixMsg"), Some(msg_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT))] {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: proc,
                hInstance: hinst.into(),
                hCursor: cursor,
                hIcon: icon,
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }
    }
}

fn menu_item(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &'static str) {
    let w = sensors::wstr(tr(text));
    unsafe {
        let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let paused = PAUSED.load(Ordering::Relaxed);
        let flag = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = menu_item(menu, MF_STRING, CMD_EDITOR, "Open editor…");
        if !sensors::pawnio::is_elevated() {
            let _ = menu_item(menu, MF_STRING, CMD_ADMIN, "Restart as administrator (CPU temperatures, fans)");
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = menu_item(menu, MF_STRING, CMD_NEXT, "Next page");
        let _ = menu_item(menu, flag(paused), CMD_PAUSE, "Pause page rotation");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = menu_item(menu, MF_STRING, CMD_FOLDER, "Open themes folder");
        let _ = menu_item(menu, MF_STRING, CMD_CONFIG, "Edit monix.json");
        let _ = menu_item(menu, MF_STRING, CMD_SENSORS, "List sensors");
        let _ = menu_item(menu, MF_STRING, CMD_RELOAD, "Reload");
        let _ = menu_item(menu, flag(autostart()), CMD_AUTOSTART, "Start with Windows");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = menu_item(menu, MF_STRING, CMD_EXIT, "Exit");
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        ..Default::default()
    };
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        // The small drawing made for the tray, not the big one shrunk.
        let small = LoadImageW(Some(hinst.into()), PCWSTR(1 as _), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_SHARED);
        nid.hIcon = small.map(|h| HICON(h.0)).unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());
    }
    for (i, c) in "Monix".encode_utf16().enumerate() {
        nid.szTip[i] = c;
    }
    nid
}

fn add_tray(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd));
    }
}

fn remove_tray(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
    }
}

unsafe extern "system" fn msg_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP || ev == WM_CONTEXTMENU {
                show_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            post(WM_CMD, wp.0 & 0xFFFF, 0);
            LRESULT(0)
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            add_tray(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Screen position of a press: pointer messages carry screen coordinates,
/// mouse messages carry client ones.
fn press_point(hwnd: HWND, msg: u32, lp: LPARAM) -> POINT {
    let mut p = POINT { x: (lp.0 & 0xFFFF) as u16 as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32 };
    if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP) {
        unsafe {
            let _ = ClientToScreen(hwnd, &mut p);
        }
    }
    p
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            post(WM_RENDER, 0, 0);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // Touch and pen (pointer messages) and the mouse share the same gesture:
        // a tap or click switches a card or goes to the next page, a swipe or drag picks the direction.
        WM_POINTERDOWN | WM_LBUTTONDOWN => {
            let p = press_point(hwnd, msg, lp);
            if msg == WM_LBUTTONDOWN {
                SetCapture(hwnd);
            }
            *PRESS.lock().unwrap() = Some(Press { x: p.x, y: p.y, at: Instant::now() });
            LRESULT(0)
        }
        WM_POINTERUP | WM_LBUTTONUP => {
            let p = press_point(hwnd, msg, lp);
            if msg == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
            if let Some(start) = PRESS.lock().unwrap().take() {
                let (dx, dy) = ((p.x - start.x).clamp(-32000, 32000), (p.y - start.y).clamp(-32000, 32000));
                if msg == WM_POINTERUP && dx.abs().max(dy.abs()) < 20 && start.at.elapsed().as_millis() > 700 {
                    // Long press with a finger = right click.
                    show_menu(hwnd);
                } else if dx.abs().max(dy.abs()) < 40 {
                    let mut c = POINT { x: start.x, y: start.y };
                    let _ = ScreenToClient(hwnd, &mut c);
                    post(WM_TAP, hwnd.0 as usize, (c.x as u16 as u32 | ((c.y as u16 as u32) << 16)) as isize);
                } else {
                    let packed = (dx as u16 as u32 | ((dy as u16 as u32) << 16)) as isize;
                    post(WM_SWIPE, hwnd.0 as usize, packed);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16;
            post(if delta < 0 { WM_NEXT } else { WM_PREV }, hwnd.0 as usize, 0);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            post(WM_CMD, wp.0 & 0xFFFF, 0);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            post(WM_RELAYOUT, 0, 0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
