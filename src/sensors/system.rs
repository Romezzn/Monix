//! CPU load and clocks, memory, page file, uptime, processes and battery.
//! Everything here uses documented Windows APIs: no driver required.

use super::pdh::{Counter, Query};
use super::{Provider, Sink};
use windows::core::w;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub struct System {
    q: Option<Query>,
    util: Option<Counter>,
    perf: Option<Counter>,
    freq: Option<Counter>,
    procs: Option<Counter>,
    threads: Option<Counter>,
    handles: Option<Counter>,
    pagefile: Option<Counter>,
    ctx: Option<Counter>,
    cpu_name: String,
}

impl System {
    pub fn new() -> Self {
        let q = Query::new();
        let add = |p: &str| q.as_ref().and_then(|q| q.add(p));
        let s = System {
            util: add(r"\Processor Information(*)\% Processor Utility"),
            perf: add(r"\Processor Information(*)\% Processor Performance"),
            freq: add(r"\Processor Information(_Total)\Processor Frequency"),
            procs: add(r"\System\Processes"),
            threads: add(r"\System\Threads"),
            handles: add(r"\Process(_Total)\Handle Count"),
            pagefile: add(r"\Paging File(_Total)\% Usage"),
            ctx: add(r"\System\Context Switches/sec"),
            cpu_name: cpu_name(),
            q,
        };
        if let Some(q) = &s.q {
            q.collect();
        }
        s
    }
}

fn cpu_name() -> String {
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    if r.is_ok() {
        super::from_wide(&buf)
    } else {
        "CPU".into()
    }
}

/// Parses "group,index" instance names into a global logical processor index.
fn core_index(name: &str) -> Option<usize> {
    let (g, n) = name.split_once(',')?;
    let g: usize = g.parse().ok()?;
    let n: usize = n.parse().ok()?;
    Some(g * 64 + n)
}

fn per_core(list: Vec<(String, f64)>) -> (Option<f64>, Vec<(usize, f64)>) {
    let mut total = None;
    let mut cores = Vec::new();
    for (name, v) in list {
        if name == "_Total" {
            total = Some(v);
        } else if let Some(i) = core_index(&name) {
            cores.push((i, v));
        }
    }
    cores.sort_by_key(|c| c.0);
    (total, cores)
}

impl Provider for System {
    fn update(&mut self, _tick: u64, out: &mut Sink) {
        const G: &str = "CPU";
        out.text("cpu.name", "CPU name", G, self.cpu_name.clone());
        if let Some(q) = &self.q {
            q.collect();
            let base = self.freq.and_then(|c| q.value(c));
            if let Some(c) = self.util {
                let (total, cores) = per_core(q.array(c));
                if let Some(t) = total {
                    out.num("cpu.load", "CPU load", G, "%", t.min(100.0));
                }
                let mut max: f64 = 0.0;
                for (i, v) in &cores {
                    let v = v.min(100.0);
                    max = max.max(v);
                    out.num(&format!("cpu.load.{i}"), &format!("Thread #{i} load"), G, "%", v);
                }
                if !cores.is_empty() {
                    out.num("cpu.load.max", "CPU max thread load", G, "%", max);
                    out.num("cpu.threads", "Logical processors", G, "", cores.len() as f64);
                }
            }
            if let (Some(c), Some(base)) = (self.perf, base) {
                let (total, cores) = per_core(q.array(c));
                if let Some(t) = total {
                    out.num("cpu.clock", "CPU clock", G, "MHz", base * t / 100.0);
                }
                let mut max: f64 = 0.0;
                for (i, v) in &cores {
                    let mhz = base * v / 100.0;
                    max = max.max(mhz);
                    out.num(&format!("cpu.clock.{i}"), &format!("Thread #{i} clock"), G, "MHz", mhz);
                }
                if !cores.is_empty() {
                    out.num("cpu.clock.max", "CPU max clock", G, "MHz", max);
                }
                out.num("cpu.clock.base", "CPU base clock", G, "MHz", base);
            }
            const S: &str = "System";
            if let Some(v) = self.procs.and_then(|c| q.value(c)) {
                out.num("sys.processes", "Processes", S, "", v);
            }
            if let Some(v) = self.threads.and_then(|c| q.value(c)) {
                out.num("sys.threads", "Threads", S, "", v);
            }
            if let Some(v) = self.handles.and_then(|c| q.value(c)) {
                out.num("sys.handles", "Handles", S, "", v);
            }
            if let Some(v) = self.ctx.and_then(|c| q.value(c)) {
                out.num("sys.context_switches", "Context switches/s", S, "", v);
            }
            if let Some(v) = self.pagefile.and_then(|c| q.value(c)) {
                out.num("mem.pagefile.usage", "Page file usage", "Memory", "%", v);
            }
        }

        out.num("sys.uptime", "Uptime", "System", "s", unsafe { GetTickCount64() } as f64 / 1000.0);

        const M: &str = "Memory";
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            let used = (m.ullTotalPhys - m.ullAvailPhys) as f64;
            out.num("mem.total", "RAM total", M, "B", m.ullTotalPhys as f64);
            out.num("mem.used", "RAM used", M, "B", used);
            out.num("mem.free", "RAM available", M, "B", m.ullAvailPhys as f64);
            out.num("mem.load", "RAM usage", M, "%", used * 100.0 / m.ullTotalPhys as f64);
            let ctotal = m.ullTotalPageFile as f64;
            let cused = (m.ullTotalPageFile - m.ullAvailPageFile) as f64;
            out.num("mem.commit.total", "Commit limit", M, "B", ctotal);
            out.num("mem.commit.used", "Committed", M, "B", cused);
            out.num("mem.commit.load", "Commit usage", M, "%", cused * 100.0 / ctotal.max(1.0));
        }

        let mut p = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut p) }.is_ok() && p.BatteryFlag != 128 && p.BatteryFlag != 255 {
            const B: &str = "Battery";
            if p.BatteryLifePercent <= 100 {
                out.num("battery.level", "Battery level", B, "%", p.BatteryLifePercent as f64);
            }
            out.text("battery.ac", "Power source", B, if p.ACLineStatus == 1 { "AC" } else { "Battery" });
            if p.BatteryLifeTime != u32::MAX {
                out.num("battery.remaining", "Battery time left", B, "s", p.BatteryLifeTime as f64);
            }
        }
    }
}
