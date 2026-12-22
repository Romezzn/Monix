//! GPUs. Any vendor: load per engine and video memory from Windows (DXGI +
//! performance counters). NVIDIA: temperature, clocks, power, fan... via
//! NVML, which ships with the NVIDIA driver (loaded at runtime, optional).
//!
//! Ids: `gpu0.name`, `gpu0.load`, `gpu0.load.3d`, `gpu0.vram.used`,
//! `gpu0.temp`, `gpu0.clock.core`, `gpu0.power`, `gpu0.fan`...

use super::pdh::{Counter, Query};
use super::{Provider, Sink};
use std::collections::HashMap;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};

struct Adapter {
    name: String,
    vendor: u32,
    luid: (u32, i32),
    vram: u64,
    nvml: Option<usize>,
}

pub struct Gpus {
    q: Option<Query>,
    engine: Option<Counter>,
    dedicated: Option<Counter>,
    shared: Option<Counter>,
    adapters: Vec<Adapter>,
    nvml: Option<nvml::Nvml>,
}

impl Gpus {
    pub fn new() -> Self {
        let q = Query::new();
        let add = |p: &str| q.as_ref().and_then(|q| q.add(p));
        let mut g = Gpus {
            engine: add(r"\GPU Engine(*)\Utilization Percentage"),
            dedicated: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            shared: add(r"\GPU Adapter Memory(*)\Shared Usage"),
            q,
            adapters: adapters(),
            nvml: nvml::Nvml::load(),
        };
        if let Some(q) = &g.q {
            q.collect();
            // Virtual display drivers clone the real adapter in DXGI; only keep
            // adapters that Windows actually tracks memory for.
            if let Some(c) = g.dedicated {
                let seen: Vec<(u32, i32)> = q.array(c).iter().filter_map(|(i, _)| parse_luid(i)).collect();
                if !seen.is_empty() {
                    g.adapters.retain(|a| seen.contains(&a.luid));
                }
            }
        }
        // Pair NVIDIA adapters with NVML devices in enumeration order.
        if let Some(n) = &g.nvml {
            let mut next = 0;
            for a in g.adapters.iter_mut() {
                if a.vendor == 0x10DE && next < n.count() {
                    a.nvml = Some(next);
                    next += 1;
                }
            }
        }
        g
    }
}

fn adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    let Ok(f) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return out };
    let mut i = 0;
    while let Ok(a) = unsafe { f.EnumAdapters1(i) } {
        i += 1;
        let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
        if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == 0x1414 {
            continue; // Microsoft Basic Render Driver
        }
        let luid = (d.AdapterLuid.LowPart, d.AdapterLuid.HighPart);
        if out.iter().any(|x: &Adapter| x.luid == luid) {
            continue;
        }
        out.push(Adapter { name: super::from_wide(&d.Description), vendor: d.VendorId, luid, vram: d.DedicatedVideoMemory as u64, nvml: None });
    }
    // Real GPUs with dedicated memory first, so `gpu0` is the main card.
    out.sort_by_key(|a| std::cmp::Reverse(a.vram));
    out
}

/// Parses `luid_0x00000000_0x0000D2B7` inside a counter instance name.
fn parse_luid(inst: &str) -> Option<(u32, i32)> {
    let i = inst.find("luid_0x")?;
    let s = &inst[i + 7..];
    let high = u32::from_str_radix(s.get(0..8)?, 16).ok()? as i32;
    let low = u32::from_str_radix(s.get(11..19)?, 16).ok()?;
    Some((low, high))
}

impl Provider for Gpus {
    fn update(&mut self, _tick: u64, out: &mut Sink) {
        const G: &str = "GPU";
        // Engine load: sum over processes per engine, then max over engines (like Task Manager).
        let mut engines: HashMap<((u32, i32), String), (String, f64)> = HashMap::new();
        let mut ded: HashMap<(u32, i32), f64> = HashMap::new();
        let mut shr: HashMap<(u32, i32), f64> = HashMap::new();
        if let Some(q) = &self.q {
            q.collect();
            if let Some(c) = self.engine {
                for (inst, v) in q.array(c) {
                    let Some(luid) = parse_luid(&inst) else { continue };
                    let Some(e) = inst.find("_eng_") else { continue };
                    let rest = &inst[e + 5..];
                    let (eng, ty) = rest.split_once("_engtype_").unwrap_or((rest, ""));
                    let ent = engines.entry((luid, eng.to_string())).or_insert((ty.to_string(), 0.0));
                    ent.1 += v;
                }
            }
            for (c, map) in [(self.dedicated, &mut ded), (self.shared, &mut shr)] {
                if let Some(c) = c {
                    for (inst, v) in q.array(c) {
                        if let Some(l) = parse_luid(&inst) {
                            *map.entry(l).or_default() += v;
                        }
                    }
                }
            }
        }

        for (i, a) in self.adapters.iter().enumerate() {
            let p = format!("gpu{i}");
            out.text(&format!("{p}.name"), &format!("GPU {i} name"), G, a.name.clone());
            let mut total: f64 = 0.0;
            let mut by_type: HashMap<String, f64> = HashMap::new();
            for ((l, _), (ty, v)) in &engines {
                if *l == a.luid {
                    let v = v.min(100.0);
                    total = total.max(v);
                    let t = by_type.entry(ty.to_lowercase()).or_default();
                    *t = t.max(v);
                }
            }
            out.num(&format!("{p}.load"), &format!("GPU {i} load"), G, "%", total);
            for (ty, key) in [("3d", "3d"), ("copy", "copy"), ("videodecode", "decode"), ("videoencode", "encode"), ("compute", "compute")] {
                let v = by_type.iter().filter(|(k, _)| k.starts_with(ty)).map(|(_, v)| *v).fold(0.0, f64::max);
                out.num(&format!("{p}.load.{key}"), &format!("GPU {i} {key} load"), G, "%", v);
            }
            if a.vram > 0 {
                out.num(&format!("{p}.vram.total"), &format!("GPU {i} VRAM total"), G, "B", a.vram as f64);
            }
            if let Some(v) = ded.get(&a.luid) {
                out.num(&format!("{p}.vram.used"), &format!("GPU {i} VRAM used"), G, "B", *v);
                if a.vram > 0 {
                    out.num(&format!("{p}.vram.load"), &format!("GPU {i} VRAM usage"), G, "%", v * 100.0 / a.vram as f64);
                    out.num(&format!("{p}.vram.free"), &format!("GPU {i} VRAM free"), G, "B", (a.vram as f64 - v).max(0.0));
                }
            }
            if let Some(v) = shr.get(&a.luid) {
                out.num(&format!("{p}.shared.used"), &format!("GPU {i} shared memory used"), G, "B", *v);
            }
            if let (Some(n), Some(idx)) = (&self.nvml, a.nvml) {
                n.read(idx, &p, i, out);
            }
        }
    }
}

mod nvml {
    //! Minimal runtime binding to NVIDIA's NVML (nvml.dll, part of the driver).
    use super::super::Sink;
    use std::ffi::c_void;
    use windows::core::{s, w};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type Dev = *mut c_void;
    type FnInit = unsafe extern "C" fn() -> i32;
    type FnCount = unsafe extern "C" fn(*mut u32) -> i32;
    type FnHandle = unsafe extern "C" fn(u32, *mut Dev) -> i32;
    type FnU32 = unsafe extern "C" fn(Dev, *mut u32) -> i32;
    type FnU32Arg = unsafe extern "C" fn(Dev, u32, *mut u32) -> i32;
    type FnUtil = unsafe extern "C" fn(Dev, *mut [u32; 2]) -> i32;
    type FnCodec = unsafe extern "C" fn(Dev, *mut u32, *mut u32) -> i32;
    type FnStr = unsafe extern "C" fn(*mut u8, u32) -> i32;
    type FnPstate = unsafe extern "C" fn(Dev, *mut i32) -> i32;

    pub struct Nvml {
        devs: Vec<Dev>,
        temp: Option<FnU32Arg>,
        clock: Option<FnU32Arg>,
        max_clock: Option<FnU32Arg>,
        power: Option<FnU32>,
        limit: Option<FnU32>,
        fan: Option<FnU32>,
        util: Option<FnUtil>,
        enc: Option<FnCodec>,
        dec: Option<FnCodec>,
        pstate: Option<FnPstate>,
        driver: String,
    }

    // NVML device handles are thread-safe per NVIDIA docs.
    unsafe impl Send for Nvml {}

    unsafe fn sym<T>(lib: HMODULE, name: windows::core::PCSTR) -> Option<T> {
        GetProcAddress(lib, name).map(|f| std::mem::transmute_copy(&f))
    }

    impl Nvml {
        pub fn load() -> Option<Self> {
            unsafe {
                let lib = LoadLibraryW(w!("nvml.dll"))
                    .or_else(|_| LoadLibraryW(w!(r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll")))
                    .ok()?;
                let init: FnInit = sym(lib, s!("nvmlInit_v2"))?;
                if init() != 0 {
                    return None;
                }
                let count_f: FnCount = sym(lib, s!("nvmlDeviceGetCount_v2"))?;
                let handle_f: FnHandle = sym(lib, s!("nvmlDeviceGetHandleByIndex_v2"))?;
                let mut count = 0;
                count_f(&mut count);
                let mut devs = Vec::new();
                for i in 0..count {
                    let mut d: Dev = std::ptr::null_mut();
                    if handle_f(i, &mut d) == 0 {
                        devs.push(d);
                    }
                }
                let mut driver = String::new();
                if let Some(f) = sym::<FnStr>(lib, s!("nvmlSystemGetDriverVersion")) {
                    let mut b = [0u8; 96];
                    if f(b.as_mut_ptr(), b.len() as u32) == 0 {
                        let end = b.iter().position(|&c| c == 0).unwrap_or(0);
                        driver = String::from_utf8_lossy(&b[..end]).into();
                    }
                }
                Some(Nvml {
                    devs,
                    temp: sym(lib, s!("nvmlDeviceGetTemperature")),
                    clock: sym(lib, s!("nvmlDeviceGetClockInfo")),
                    max_clock: sym(lib, s!("nvmlDeviceGetMaxClockInfo")),
                    power: sym(lib, s!("nvmlDeviceGetPowerUsage")),
                    limit: sym(lib, s!("nvmlDeviceGetEnforcedPowerLimit")),
                    fan: sym(lib, s!("nvmlDeviceGetFanSpeed")),
                    util: sym(lib, s!("nvmlDeviceGetUtilizationRates")),
                    enc: sym(lib, s!("nvmlDeviceGetEncoderUtilization")),
                    dec: sym(lib, s!("nvmlDeviceGetDecoderUtilization")),
                    pstate: sym(lib, s!("nvmlDeviceGetPerformanceState")),
                    driver,
                })
            }
        }

        pub fn count(&self) -> usize {
            self.devs.len()
        }

        pub fn read(&self, idx: usize, p: &str, i: usize, out: &mut Sink) {
            const G: &str = "GPU";
            let d = self.devs[idx];
            let mut v = 0u32;
            unsafe {
                if let Some(f) = self.temp {
                    if f(d, 0, &mut v) == 0 {
                        out.num(&format!("{p}.temp"), &format!("GPU {i} temperature"), G, "°C", v as f64);
                    }
                }
                if let Some(f) = self.clock {
                    for (k, t) in [("core", 0u32), ("mem", 2), ("video", 3)] {
                        if f(d, t, &mut v) == 0 {
                            out.num(&format!("{p}.clock.{k}"), &format!("GPU {i} {k} clock"), G, "MHz", v as f64);
                        }
                    }
                }
                if let Some(f) = self.max_clock {
                    if f(d, 0, &mut v) == 0 {
                        out.num(&format!("{p}.clock.core_max"), &format!("GPU {i} max core clock"), G, "MHz", v as f64);
                    }
                }
                if let Some(f) = self.power {
                    if f(d, &mut v) == 0 {
                        out.num(&format!("{p}.power"), &format!("GPU {i} power"), G, "W", v as f64 / 1000.0);
                    }
                }
                if let Some(f) = self.limit {
                    if f(d, &mut v) == 0 {
                        out.num(&format!("{p}.power.limit"), &format!("GPU {i} power limit"), G, "W", v as f64 / 1000.0);
                    }
                }
                if let Some(f) = self.fan {
                    if f(d, &mut v) == 0 {
                        out.num(&format!("{p}.fan"), &format!("GPU {i} fan"), G, "%", v as f64);
                    }
                }
                if let Some(f) = self.util {
                    let mut u = [0u32; 2];
                    if f(d, &mut u) == 0 {
                        out.num(&format!("{p}.load.core"), &format!("GPU {i} core load (driver)"), G, "%", u[0] as f64);
                        out.num(&format!("{p}.load.memctl"), &format!("GPU {i} memory controller load"), G, "%", u[1] as f64);
                    }
                }
                let mut period = 0u32;
                if let Some(f) = self.enc {
                    if f(d, &mut v, &mut period) == 0 {
                        out.num(&format!("{p}.load.nvenc"), &format!("GPU {i} NVENC load"), G, "%", v as f64);
                    }
                }
                if let Some(f) = self.dec {
                    if f(d, &mut v, &mut period) == 0 {
                        out.num(&format!("{p}.load.nvdec"), &format!("GPU {i} NVDEC load"), G, "%", v as f64);
                    }
                }
                if let Some(f) = self.pstate {
                    let mut ps = 0i32;
                    if f(d, &mut ps) == 0 && ps < 32 {
                        out.text(&format!("{p}.pstate"), &format!("GPU {i} performance state"), G, format!("P{ps}"));
                    }
                }
            }
            if !self.driver.is_empty() {
                out.text(&format!("{p}.driver"), &format!("GPU {i} driver"), G, self.driver.clone());
            }
        }
    }
}
