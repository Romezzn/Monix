//! Monix: a lightweight sensor panel for auxiliary screens.
//! https://github.com/Romezzn/Monix (MIT licensed)

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backdrop;
mod config;
mod editor;
mod glass;
mod groups;
mod i18n;
mod monitors;
mod render;
mod sensors;

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, GetPriorityClass, OpenMutexW, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

const HELP: &str = "Monix - lightweight sensor panel

Usage: Monix.exe [option]
  (none)       Run the panels configured in monix.json
  --edit [theme]
               Open the visual theme editor
  --sensors [file]
               Print (or save) every detected sensor id with its current value
  --monitors   Print the connected screens (for the \"monitor\" setting)
  --snapshot <theme> <out.png> [page] [view]
               Render a theme to an image with live sensor values
  --help       Show this help
";

const HELP_ES: &str = "Monix - panel de sensores ligero

Uso: Monix.exe [opción]
  (ninguna)    Muestra los paneles configurados en monix.json
  --edit [tema]
               Abre el editor visual de temas
  --sensors [archivo]
               Muestra (o guarda) el id de cada sensor detectado con su valor actual
  --monitors   Muestra las pantallas conectadas (para el ajuste \"monitor\")
  --snapshot <tema> <salida.png> [página] [vista]
               Dibuja un tema en una imagen con valores reales de los sensores
  --help       Muestra esta ayuda
";

fn help() -> &'static str {
    if i18n::lang() == i18n::Lang::Es { HELP_ES } else { HELP }
}

fn main() {
    // Interface language from monix.json (default: the Windows language).
    let cfg: config::Config = config::load_json(&config::root_dir().join("monix.json")).unwrap_or_default();
    i18n::set(&cfg.language);
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
    match args.first().map(String::as_str) {
        Some("--help" | "-h" | "/?") => print!("{}", help()),
        Some("--edit") => {
            if let Err(e) = editor::run(args.get(1).cloned()) {
                let _ = std::fs::write(config::root_dir().join("monix.log"), format!("Editor: {e}\n"));
            }
        }
        Some("--monitors") => {
            for m in monitors::list() {
                println!(
                    "{:<3} {:<14} {:>5}x{:<5} at ({}, {}){}  {}",
                    m.number,
                    m.device,
                    m.w,
                    m.h,
                    m.x,
                    m.y,
                    if m.primary { " primary" } else { "" },
                    m.name
                );
            }
        }
        Some("--sensors") => {
            let interval = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1000));
            let snap = sensors::start(interval, || {});
            // Rates need two samples.
            std::thread::sleep(std::time::Duration::from_millis(2300));
            let report = app::sensor_report(&snap);
            match args.get(1) {
                Some(file) => {
                    let _ = std::fs::write(file, report);
                }
                None => print!("{report}"),
            }
        }
        Some("--snapshot") => {
            let theme = args.get(1).cloned().unwrap_or_else(|| "default-liquidglass".into());
            let out = args.get(2).cloned().unwrap_or_else(|| format!("{theme}.png"));
            let page = args.get(3).and_then(|p| p.parse().ok()).unwrap_or(0);
            let view = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(1);
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            if let Err(e) = app::snapshot(&theme, std::path::Path::new(&out), page, view) {
                eprintln!("{}", i18n::trf("Snapshot failed: {}", &[&e]));
            }
        }
        Some("--after-restart") => run(true),
        Some(other) => {
            eprintln!("{}\n", i18n::trf("Unknown option: {}", &[&other]));
            print!("{}", help());
        }
        None => run(false),
    }
}

const INSTANCE: windows::core::PCWSTR = w!("Local\\Monix.SingleInstance");

/// Opened by hand without administrator rights: the logon task that "Start
/// with Windows" created can start Monix with them, without asking again.
/// True once that other Monix is up.
fn start_elevated() -> bool {
    if sensors::pawnio::is_elevated() || !app::run_task() {
        return false;
    }
    for _ in 0..80 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        unsafe {
            match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, INSTANCE) {
                Ok(m) => {
                    let _ = CloseHandle(m);
                    return true;
                }
                Err(e) if e.code() != ERROR_FILE_NOT_FOUND.to_hresult() => return true,
                Err(_) => {}
            }
        }
    }
    false
}

fn run(after_restart: bool) {
    unsafe {
        let mut mutex = CreateMutexW(None, true, INSTANCE);
        // An elevated Monix doesn't let a normal one touch its mutex.
        let exists = matches!(GetLastError(), ERROR_ALREADY_EXISTS | ERROR_ACCESS_DENIED);
        if !exists && !after_restart {
            if let Ok(m) = &mutex {
                let _ = CloseHandle(*m);
            }
            if start_elevated() {
                return;
            }
            mutex = CreateMutexW(None, true, INSTANCE);
        }
        // Tasks start with low priority, which makes animations stutter.
        if GetPriorityClass(GetCurrentProcess()) == BELOW_NORMAL_PRIORITY_CLASS.0 {
            let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
        }
        if exists && after_restart {
            // Restarted elevated: wait for the old instance to close.
            if let Ok(m) = &mutex {
                windows::Win32::System::Threading::WaitForSingleObject(*m, 15000);
            }
        } else if exists {
            // Already running: a second launch opens the editor instead.
            let _ = editor::run(None);
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    if let Err(e) = app::App::run() {
        let log = config::root_dir().join("monix.log");
        let _ = std::fs::write(log, format!("Fatal: {e}\n"));
    }
}
