//! CPU temperatures, voltage and package power through PawnIO.
//!
//! Intel: digital thermal sensor per core (IA32_THERM_STATUS), package
//! (IA32_PACKAGE_THERM_STATUS), VID (IA32_PERF_STATUS) and RAPL energy.
//! AMD Zen (family 17h-1Ah): Tctl and per-CCD temperatures via SMN, RAPL.
//!
//! Ids: `cpu.temp` (package / Tctl), `cpu.temp.max`, `cpu.temp.avg`,
//! `cpu.temp.core3`, `cpu.temp.ccd0`, `cpu.power`, `cpu.power.cores`, `cpu.voltage`.

use super::pawnio::{self, Lib, Module, SharedLock};
use super::{Provider, Sink};
use std::time::Instant;
use windows::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, RelationProcessorCore, GROUP_AFFINITY};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadGroupAffinity};

const READ_MSR: &[u8] = b"ioctl_read_msr\0";
const READ_SMN: &[u8] = b"ioctl_read_smn\0";

#[derive(Clone, Debug)]
pub struct Core {
    group: u16,
    mask: usize,
    efficiency: u8,
}

/// Physical cores with the affinity of their first logical processor.
pub fn cores() -> Vec<Core> {
    let mut len = 0u32;
    unsafe {
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len);
    }
    let mut buf = vec![0u8; len as usize];
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(buf.as_mut_ptr() as *mut _), &mut len) }.is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 48 <= len as usize {
        let size = u32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap()) as usize;
        let efficiency = buf[off + 9];
        let mask = usize::from_le_bytes(buf[off + 32..off + 40].try_into().unwrap());
        let group = u16::from_le_bytes(buf[off + 40..off + 42].try_into().unwrap());
        if mask != 0 {
            out.push(Core { group, mask: mask & mask.wrapping_neg(), efficiency });
        }
        if size == 0 {
            break;
        }
        off += size;
    }
    out
}

/// Runs `f` with the current thread pinned to `core`.
fn on_core<T>(core: &Core, f: impl FnOnce() -> T) -> T {
    unsafe {
        let th = GetCurrentThread();
        let want = GROUP_AFFINITY { Mask: core.mask, Group: core.group, Reserved: [0; 3] };
        let mut prev = GROUP_AFFINITY::default();
        let pinned = SetThreadGroupAffinity(th, &want, Some(&mut prev)).as_bool();
        let v = f();
        if pinned {
            let _ = SetThreadGroupAffinity(th, &prev, None);
        }
        v
    }
}

#[derive(PartialEq)]
enum Vendor {
    Intel,
    Amd { family: u32, model: u32 },
    Other,
}

#[allow(unused_unsafe)]
fn vendor() -> Vendor {
    use std::arch::x86_64::__cpuid;
    unsafe {
        let v = __cpuid(0);
        let mut id = [0u8; 12];
        id[0..4].copy_from_slice(&v.ebx.to_le_bytes());
        id[4..8].copy_from_slice(&v.edx.to_le_bytes());
        id[8..12].copy_from_slice(&v.ecx.to_le_bytes());
        match &id {
            b"GenuineIntel" => Vendor::Intel,
            b"AuthenticAMD" | b"HygonGenuine" => {
                let f = __cpuid(1).eax;
                let base = (f >> 8) & 0xF;
                let family = if base == 0xF { base + ((f >> 20) & 0xFF) } else { base };
                let model = ((f >> 4) & 0xF) | (((f >> 16) & 0xF) << 4);
                Vendor::Amd { family, model }
            }
            _ => Vendor::Other,
        }
    }
}

/// Converts RAPL energy counters into watts.
struct Energy {
    last: Option<(u64, Instant)>,
}

impl Energy {
    fn watts(&mut self, raw: u64, joules_per_unit: f64) -> Option<f64> {
        let now = Instant::now();
        let raw = raw & 0xFFFF_FFFF;
        let w = self.last.and_then(|(prev, t)| {
            let dt = now.duration_since(t).as_secs_f64();
            let delta = if raw >= prev { raw - prev } else { raw + (1u64 << 32) - prev };
            (dt > 0.05).then(|| delta as f64 * joules_per_unit / dt)
        });
        self.last = Some((raw, now));
        w
    }
}

pub struct CpuTemps {
    m: Module,
    vendor: Vendor,
    cores: Vec<Core>,
    tjmax: f64,
    energy_unit: f64,
    pkg: Energy,
    pp0: Energy,
    pci: Option<SharedLock>,
    names: Vec<String>,
}

impl CpuTemps {
    pub fn new(lib: &Lib) -> Result<Self, String> {
        let vendor = vendor();
        let blob = match vendor {
            Vendor::Intel => pawnio::INTEL_MSR,
            Vendor::Amd { family, .. } if (0x17..=0x1A).contains(&family) => pawnio::AMD_FAMILY17,
            _ => return Err("CPU not supported".into()),
        };
        let m = lib.module(blob).map_err(|e| format!("CPU module: 0x{:08X}", e as u32))?;
        let cores = cores();
        // Name cores like Intel does on hybrid CPUs: P-cores first, then E-cores.
        let hybrid = cores.iter().any(|c| c.efficiency != cores[0].efficiency);
        let top = cores.iter().map(|c| c.efficiency).max().unwrap_or(0);
        let (mut np, mut ne) = (0, 0);
        let names = cores
            .iter()
            .map(|c| {
                if !hybrid {
                    np += 1;
                    format!("Core #{}", np - 1)
                } else if c.efficiency == top {
                    np += 1;
                    format!("P-Core #{}", np - 1)
                } else {
                    ne += 1;
                    format!("E-Core #{}", ne - 1)
                }
            })
            .collect();
        let mut t = CpuTemps {
            m,
            cores,
            tjmax: 100.0,
            energy_unit: 0.0,
            pkg: Energy { last: None },
            pp0: Energy { last: None },
            pci: None,
            names,
            vendor,
        };
        match t.vendor {
            Vendor::Intel => {
                if let Some(v) = t.m.call1(READ_MSR, &[0x1A2]) {
                    let tj = ((v >> 16) & 0xFF) as f64;
                    if tj > 50.0 {
                        t.tjmax = tj;
                    }
                }
                if let Some(v) = t.m.call1(READ_MSR, &[0x606]) {
                    t.energy_unit = 1.0 / (1u64 << ((v >> 8) & 0x1F)) as f64;
                }
            }
            Vendor::Amd { .. } => {
                t.pci = SharedLock::new(pawnio::PCI_MUTEX);
                if let Some(v) = t.m.call1(READ_MSR, &[0xC001_0299]) {
                    t.energy_unit = 1.0 / (1u64 << ((v >> 8) & 0x1F)) as f64;
                }
            }
            Vendor::Other => {}
        }
        Ok(t)
    }

    fn intel(&mut self, out: &mut Sink) {
        const G: &str = "CPU";
        let mut temps = Vec::new();
        let mut vmax: f64 = 0.0;
        for (i, c) in self.cores.iter().enumerate() {
            let (therm, perf) = on_core(c, || (self.m.call1(READ_MSR, &[0x19C]), self.m.call1(READ_MSR, &[0x198])));
            if let Some(v) = therm {
                if v & (1 << 31) != 0 {
                    let t = self.tjmax - ((v >> 16) & 0x7F) as f64;
                    temps.push(t);
                    out.num(&format!("cpu.temp.core{i}"), &format!("{} temperature", self.names[i]), G, "°C", t);
                }
            }
            if let Some(v) = perf {
                let vid = ((v >> 32) & 0xFFFF) as f64 / 8192.0;
                if vid > 0.2 && vid < 2.0 {
                    vmax = vmax.max(vid);
                }
            }
        }
        if let Some(v) = self.m.call1(READ_MSR, &[0x1B1]) {
            if v & (1 << 31) != 0 {
                out.num("cpu.temp", "CPU package temperature", G, "°C", self.tjmax - ((v >> 16) & 0x7F) as f64);
            }
        }
        out.num("cpu.tjmax", "CPU TjMax", G, "°C", self.tjmax);
        if vmax > 0.0 {
            out.num("cpu.voltage", "CPU core voltage (VID)", G, "V", vmax);
        }
        if self.energy_unit > 0.0 {
            if let Some(w) = self.m.call1(READ_MSR, &[0x611]).and_then(|r| self.pkg.watts(r, self.energy_unit)) {
                out.num("cpu.power", "CPU package power", G, "W", w);
            }
            if let Some(w) = self.m.call1(READ_MSR, &[0x639]).and_then(|r| self.pp0.watts(r, self.energy_unit)) {
                out.num("cpu.power.cores", "CPU cores power", G, "W", w);
            }
        }
        summary(out, &temps);
    }

    fn amd(&mut self, out: &mut Sink, family: u32, model: u32) {
        const G: &str = "CPU";
        let smn = |m: &Module, addr: u64| m.call1(READ_SMN, &[addr]);
        let (tctl, ccds) = match &self.pci {
            Some(lock) => lock
                .with(|| {
                    let tctl = smn(&self.m, 0x0005_9800);
                    // Zen 4 / Zen 5 moved the CCD sensors.
                    let base = if family >= 0x1A || (family == 0x19 && model >= 0x60) { 0x0005_9B08 } else { 0x0005_9954 };
                    let ccds: Vec<Option<u64>> = (0..8).map(|i| smn(&self.m, base + i * 4)).collect();
                    (tctl, ccds)
                })
                .unwrap_or((None, Vec::new())),
            None => (None, Vec::new()),
        };
        let mut temps = Vec::new();
        if let Some(v) = tctl {
            let mut t = ((v >> 21) & 0x7FF) as f64 / 8.0;
            if v & (1 << 19) != 0 {
                t -= 49.0;
            }
            out.num("cpu.temp", "CPU temperature (Tctl)", G, "°C", t);
        }
        for (i, v) in ccds.into_iter().enumerate() {
            let Some(v) = v else { continue };
            if v & 0x800 == 0 {
                continue;
            }
            let t = (v & 0x7FF) as f64 / 8.0 - 49.0;
            if t > 0.0 && t < 125.0 {
                temps.push(t);
                out.num(&format!("cpu.temp.ccd{i}"), &format!("CCD{} temperature", i + 1), G, "°C", t);
            }
        }
        if self.energy_unit > 0.0 {
            if let Some(w) = self.m.call1(READ_MSR, &[0xC001_029B]).and_then(|r| self.pkg.watts(r, self.energy_unit)) {
                out.num("cpu.power", "CPU package power", G, "W", w);
            }
        }
        summary(out, &temps);
    }
}

fn summary(out: &mut Sink, temps: &[f64]) {
    if temps.is_empty() {
        return;
    }
    let max = temps.iter().cloned().fold(f64::MIN, f64::max);
    let avg = temps.iter().sum::<f64>() / temps.len() as f64;
    out.num("cpu.temp.max", "CPU hottest core", "CPU", "°C", max);
    out.num("cpu.temp.avg", "CPU average core temperature", "CPU", "°C", avg);
}

impl Provider for CpuTemps {
    fn update(&mut self, _tick: u64, out: &mut Sink) {
        match self.vendor {
            Vendor::Intel => self.intel(out),
            Vendor::Amd { family, model } => self.amd(out, family, model),
            Vendor::Other => {}
        }
    }
}
