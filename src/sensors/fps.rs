//! Frames per second of the game in front, counted from the "present" events
//! Windows itself publishes (ETW, the same source PresentMon uses). Nothing is
//! injected into the game. Needs administrator rights.
//!
//! Ids: `fps`, `fps.app`. They only exist while a game is drawing.

use super::{Provider, Sink};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::{w, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const SESSION: PCWSTR = w!("Monix FPS");
/// Provider, keyword and event id of each kind of present.
const DXGI: (GUID, u64, u16) = (GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9), u64::MAX, 42);
const D3D9: (GUID, u64, u16) = (GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9), u64::MAX, 1);
/// Seen by the kernel whatever the game uses: the only one for Vulkan and OpenGL.
const KERNEL: (GUID, u64, u16) = (GUID::from_u128(0x802EC45A_1E99_4B83_9920_87C98277BA9D), 0x8000000, 184);

/// Only the running panel measures; the editor would steal its session.
pub static ENABLED: AtomicBool = AtomicBool::new(false);

#[derive(Default, Clone, Copy, Debug)]
struct Count {
    api: u32,
    kernel: u32,
}
static COUNTS: Mutex<Option<HashMap<u32, Count>>> = Mutex::new(None);

unsafe extern "system" fn on_event(r: *mut EVENT_RECORD) {
    let h = &(*r).EventHeader;
    let kernel = h.ProviderId == KERNEL.0;
    let want = if kernel { KERNEL.2 } else if h.ProviderId == DXGI.0 { DXGI.2 } else { D3D9.2 };
    if h.EventDescriptor.Id != want {
        return;
    }
    if let Ok(mut c) = COUNTS.lock() {
        let e = c.get_or_insert_with(HashMap::new).entry(h.ProcessId).or_default();
        if kernel {
            e.kernel += 1;
        } else {
            e.api += 1;
        }
    }
}

/// Session settings, with room for the name Windows writes after them.
#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn props() -> Props {
    let mut p: Props = unsafe { std::mem::zeroed() };
    p.p.Wnode.BufferSize = std::mem::size_of::<Props>() as u32;
    p.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.p.Wnode.ClientContext = 1;
    p.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p.p.BufferSize = 64;
    p.p.FlushTimer = 1;
    p.p.LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    p
}

/// Ends the session; without this it would outlive Monix.
pub fn stop() {
    if ENABLED.load(Ordering::Relaxed) {
        end_session();
    }
}

fn end_session() {
    unsafe {
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), SESSION, &mut props().p, EVENT_TRACE_CONTROL_STOP);
    }
}

fn start() -> bool {
    unsafe {
        // One may be left from a Monix that was killed.
        end_session();
        let mut session = CONTROLTRACE_HANDLE::default();
        if StartTraceW(&mut session, SESSION, &mut props().p) != ERROR_SUCCESS {
            return false;
        }
        for (guid, keyword, id) in [DXGI, D3D9, KERNEL] {
            // Only this event leaves the provider, so the cost stays tiny.
            let mut ids = EVENT_FILTER_EVENT_ID { FilterIn: true, Reserved: 0, Count: 1, Events: [id] };
            let mut filter = EVENT_FILTER_DESCRIPTOR { Ptr: &mut ids as *mut _ as u64, Size: std::mem::size_of_val(&ids) as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
            let params = ENABLE_TRACE_PARAMETERS { Version: ENABLE_TRACE_PARAMETERS_VERSION_2, EnableFilterDesc: &mut filter, FilterDescCount: 1, ..Default::default() };
            let _ = EnableTraceEx2(session, &guid, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, keyword, 0, 0, Some(&params));
        }
        std::thread::Builder::new()
            .name("fps".into())
            .spawn(|| {
                let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(SESSION.0 as *mut u16), ..Default::default() };
                log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
                log.Anonymous2.EventRecordCallback = Some(on_event);
                let h = OpenTraceW(&mut log);
                if h.Value != u64::MAX {
                    let _ = ProcessTrace(&[h], None, None); // until the session ends
                    let _ = CloseTrace(h);
                }
            })
            .is_ok()
    }
}

/// Programs that draw all the time without being games.
const NOT_GAMES: &[&str] = &[
    "monix", "explorer", "dwm", "firefox", "chrome", "msedge", "msedgewebview2", "opera", "brave", "vivaldi", "code", "claude", "discord", "steam", "steamwebhelper", "epicgameslauncher",
    "spotify", "slack", "teams", "ms-teams", "whatsapp", "telegram", "obs64", "vlc", "taskmgr", "applicationframehost", "windowsterminal", "searchhost", "startmenuexperiencehost",
    "shellexperiencehost", "textinputhost", "lockapp", "systemsettings", "wallpaper32", "wallpaper64", "notepad", "devenv", "photoshop", "nvidia app", "nvidia overlay",
];

fn program(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned())
    }
}

fn is_game(name: &str) -> bool {
    !NOT_GAMES.contains(&name.to_lowercase().as_str())
}

pub struct Fps {
    last: Instant,
    /// Game being followed. It stays while it draws, so tapping the panel or
    /// answering a message on another screen doesn't lose it.
    game: Option<(u32, String)>,
}

impl Fps {
    pub fn new() -> Option<Fps> {
        (ENABLED.load(Ordering::Relaxed) && start()).then(|| Fps { last: Instant::now(), game: None })
    }

    /// Presents per second of every program since the last call.
    fn rates(&mut self) -> HashMap<u32, (f64, f64)> {
        let secs = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();
        let counts = COUNTS.lock().unwrap().take().unwrap_or_default();
        counts.into_iter().map(|(pid, c)| (pid, (c.api as f64 / secs, c.kernel as f64 / secs))).collect()
    }
}

/// What the game itself presents; the kernel's count when it uses another API.
fn best((api, kernel): (f64, f64)) -> f64 {
    if api >= 1.0 { api } else { kernel }
}

impl Provider for Fps {
    fn update(&mut self, _tick: u64, out: &mut Sink) {
        let rates = self.rates();
        let of = |pid: u32| rates.get(&pid).map_or(0.0, |r| best(*r));
        let mut front = 0;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front));
        }
        if self.game.as_ref().map(|g| g.0) != Some(front) && of(front) >= 5.0 {
            if let Some(name) = program(front).filter(|n| is_game(n)) {
                self.game = Some((front, name));
            }
        }
        if let Some((pid, name)) = &self.game {
            let v = of(*pid);
            if v < 1.0 {
                self.game = None;
                return;
            }
            out.num("fps", "Frames per second", "Game", "FPS", v);
            out.text("fps.app", "Program", "Game", name.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_right_presents() {
        assert_eq!(best((60.0, 120.0)), 60.0);
        assert_eq!(best((0.0, 144.0)), 144.0);
        assert!(!is_game("Firefox") && is_game("Cyberpunk2077"));
    }

    /// Needs admin and MONIX_FPS_PID, a program known to draw about 30 fps.
    #[test]
    #[ignore]
    fn measures_a_known_program() {
        let pid: u32 = std::env::var("MONIX_FPS_PID").unwrap().parse().unwrap();
        ENABLED.store(true, Ordering::Relaxed);
        let mut f = Fps::new().expect("ETW session");
        std::thread::sleep(std::time::Duration::from_secs(3));
        f.rates();
        std::thread::sleep(std::time::Duration::from_secs(5));
        let r = f.rates();
        stop();
        for (p, v) in &r {
            println!("{:<28} {p:>6}  api {:6.1}  kernel {:6.1}", program(*p).unwrap_or_default(), v.0, v.1);
        }
        let v = best(r[&pid]);
        assert!((20.0..=45.0).contains(&v), "{v}");
    }
}
