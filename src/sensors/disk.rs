//! Drives: volumes (capacity, free space), physical disks (model, size,
//! activity, throughput) and health (NVMe health log / SATA SMART).
//!
//! Ids: `vol.c.free`, `vol.c.usage`, `disk0.model`, `disk0.temp`,
//! `disk0.health`, `disk0.read`, `disk0.activity`...
//! Health data may require running Monix as administrator on some systems.

use super::pdh::{Counter, Query};
use super::{wstr, Provider, Sink};
use std::collections::BTreeMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
const SMART_RCV_DRIVE_DATA: u32 = 0x0007_C088;

const STORAGE_DEVICE_PROPERTY: u32 = 0;
const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 52;

#[derive(Default, Clone)]
struct Volume {
    letter: char,
    label: String,
    fs: String,
    total: u64,
    free: u64,
    disk: Option<u32>,
    removable: bool,
}

#[derive(Default, Clone)]
struct Disk {
    model: String,
    bus: &'static str,
    size: u64,
    temp: Option<f64>,
    health: Option<f64>,
    status: Option<String>,
    hours: Option<f64>,
    cycles: Option<f64>,
    unsafe_shutdowns: Option<f64>,
    media_errors: Option<f64>,
    reallocated: Option<f64>,
    read_total: Option<f64>,
    written: Option<f64>,
}

pub struct Disks {
    q: Option<Query>,
    p_read: Option<Counter>,
    p_write: Option<Counter>,
    p_idle: Option<Counter>,
    l_read: Option<Counter>,
    l_write: Option<Counter>,
    vols: Vec<Volume>,
    disks: BTreeMap<u32, Disk>,
}

impl Disks {
    pub fn new() -> Self {
        let q = Query::new();
        let add = |p: &str| q.as_ref().and_then(|q| q.add(p));
        Disks {
            p_read: add(r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
            p_write: add(r"\PhysicalDisk(*)\Disk Write Bytes/sec"),
            p_idle: add(r"\PhysicalDisk(*)\% Idle Time"),
            l_read: add(r"\LogicalDisk(*)\Disk Read Bytes/sec"),
            l_write: add(r"\LogicalDisk(*)\Disk Write Bytes/sec"),
            q,
            vols: Vec::new(),
            disks: BTreeMap::new(),
        }
    }
}

impl Provider for Disks {
    fn update(&mut self, tick: u64, out: &mut Sink) {
        if tick % 5 == 0 {
            self.vols = volumes();
        }
        if tick % 30 == 0 {
            self.disks = physical_disks();
        }

        const V: &str = "Volumes";
        for v in &self.vols {
            let l = v.letter.to_ascii_lowercase();
            let n = format!("{}:", v.letter);
            let p = format!("vol.{l}");
            out.text(&format!("{p}.label"), &format!("{n} label"), V, if v.label.is_empty() { "Local disk".to_string() } else { v.label.clone() });
            out.text(&format!("{p}.fs"), &format!("{n} file system"), V, v.fs.clone());
            out.text(&format!("{p}.type"), &format!("{n} type"), V, if v.removable { "Removable" } else { "Fixed" });
            out.num(&format!("{p}.total"), &format!("{n} capacity"), V, "B", v.total as f64);
            out.num(&format!("{p}.free"), &format!("{n} free"), V, "B", v.free as f64);
            out.num(&format!("{p}.used"), &format!("{n} used"), V, "B", v.total.saturating_sub(v.free) as f64);
            if v.total > 0 {
                out.num(&format!("{p}.usage"), &format!("{n} usage"), V, "%", (v.total - v.free) as f64 * 100.0 / v.total as f64);
                out.num(&format!("{p}.free_pct"), &format!("{n} free %"), V, "%", v.free as f64 * 100.0 / v.total as f64);
            }
            if let Some(d) = v.disk {
                out.num(&format!("{p}.disk"), &format!("{n} physical disk #"), V, "", d as f64);
            }
        }

        const D: &str = "Disks";
        for (n, d) in &self.disks {
            let p = format!("disk{n}");
            out.text(&format!("{p}.model"), &format!("Disk {n} model"), D, d.model.clone());
            out.text(&format!("{p}.bus"), &format!("Disk {n} interface"), D, d.bus);
            out.num(&format!("{p}.size"), &format!("Disk {n} size"), D, "B", d.size as f64);
            let letters: Vec<String> = self.vols.iter().filter(|v| v.disk == Some(*n)).map(|v| format!("{}:", v.letter)).collect();
            out.text(&format!("{p}.volumes"), &format!("Disk {n} volumes"), D, letters.join(" "));
            let opt = |out: &mut Sink, k: &str, name: &str, unit: &'static str, v: Option<f64>| {
                if let Some(v) = v {
                    out.num(&format!("{p}.{k}"), &format!("Disk {n} {name}"), D, unit, v);
                }
            };
            opt(out, "temp", "temperature", "°C", d.temp);
            opt(out, "health", "health", "%", d.health);
            opt(out, "power_on", "power-on time", "h", d.hours);
            opt(out, "power_cycles", "power cycles", "", d.cycles);
            opt(out, "unsafe_shutdowns", "unsafe shutdowns", "", d.unsafe_shutdowns);
            opt(out, "media_errors", "media errors", "", d.media_errors);
            opt(out, "reallocated", "reallocated sectors", "", d.reallocated);
            opt(out, "data_read", "data read (lifetime)", "B", d.read_total);
            opt(out, "data_written", "data written (lifetime)", "B", d.written);
            if let Some(s) = &d.status {
                out.text(&format!("{p}.status"), &format!("Disk {n} status"), D, s.clone());
            }
        }

        let Some(q) = &self.q else { return };
        q.collect();
        let mut emit_phys = |c: Option<Counter>, k: &str, name: &str, unit: &'static str, f: fn(f64) -> f64| {
            if let Some(c) = c {
                for (inst, v) in q.array(c) {
                    let Some(n) = inst.split_whitespace().next().and_then(|s| s.parse::<u32>().ok()) else { continue };
                    out.num(&format!("disk{n}.{k}"), &format!("Disk {n} {name}"), D, unit, f(v));
                }
            }
        };
        emit_phys(self.p_read, "read", "read speed", "B/s", |v| v);
        emit_phys(self.p_write, "write", "write speed", "B/s", |v| v);
        emit_phys(self.p_idle, "activity", "activity", "%", |v| (100.0 - v).clamp(0.0, 100.0));
        for (c, k, name) in [(self.l_read, "read", "read speed"), (self.l_write, "write", "write speed")] {
            if let Some(c) = c {
                for (inst, v) in q.array(c) {
                    let b = inst.as_bytes();
                    if b.len() == 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
                        let l = (b[0] as char).to_ascii_lowercase();
                        out.num(&format!("vol.{l}.{k}"), &format!("{}: {name}", l.to_ascii_uppercase()), V, "B/s", v);
                    }
                }
            }
        }
    }
}

fn volumes() -> Vec<Volume> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = wstr(&format!("{letter}:\\"));
        let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
        // 2 = removable, 3 = fixed. Skip network, optical and RAM disks.
        if kind != 2 && kind != 3 {
            continue;
        }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut avail), Some(&mut total), Some(&mut free)) }.is_err() {
            continue;
        }
        let mut label = [0u16; 261];
        let mut fs = [0u16; 261];
        let _ = unsafe { GetVolumeInformationW(PCWSTR(root.as_ptr()), Some(&mut label), None, None, None, Some(&mut fs)) };
        out.push(Volume {
            letter,
            label: super::from_wide(&label),
            fs: super::from_wide(&fs),
            total,
            free: avail,
            disk: volume_disk(letter),
            removable: kind == 2,
        });
    }
    out
}

fn open(path: &str, rw: bool) -> Option<HANDLE> {
    let w = wstr(path);
    let access = if rw { 0x8000_0000 | 0x4000_0000 } else { 0 };
    unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()
    }
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn ioctl(h: HANDLE, code: u32, input: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut ret = 0u32;
    let inp = (!input.is_empty()).then(|| input.as_ptr() as *const _);
    unsafe {
        DeviceIoControl(h, code, inp, input.len() as u32, Some(out.as_mut_ptr() as *mut _), out.len() as u32, Some(&mut ret), None)
    }
    .ok()
    .map(|_| ret as usize)
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
/// NVMe 128-bit counters; the high half is zero in practice.
fn u128le(b: &[u8], o: usize) -> f64 {
    u128::from_le_bytes(b[o..o + 16].try_into().unwrap()) as f64
}

fn volume_disk(letter: char) -> Option<u32> {
    let h = Handle(open(&format!("\\\\.\\{letter}:"), false)?);
    let mut buf = [0u8; 256];
    ioctl(h.0, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut buf)?;
    (u32le(&buf, 0) > 0).then(|| u32le(&buf, 8))
}

fn property_query(id: u32) -> [u8; 12] {
    let mut q = [0u8; 12];
    q[0..4].copy_from_slice(&id.to_le_bytes());
    q
}

fn bus_name(b: u32) -> &'static str {
    match b {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "IEEE 1394",
        5 => "SSA",
        6 => "Fibre",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "File-backed",
        16 => "Spaces",
        17 => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => "Unknown",
    }
}

fn physical_disks() -> BTreeMap<u32, Disk> {
    let mut out = BTreeMap::new();
    for n in 0..32u32 {
        let path = format!("\\\\.\\PhysicalDrive{n}");
        // Read/write access lets us query health data (needs admin); fall back to query-only.
        let (h, rw) = match open(&path, true) {
            Some(h) => (Handle(h), true),
            None => match open(&path, false) {
                Some(h) => (Handle(h), false),
                None => continue,
            },
        };
        let mut d = Disk::default();

        let mut buf = vec![0u8; 1024];
        let mut bus = 0;
        if ioctl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, &property_query(STORAGE_DEVICE_PROPERTY), &mut buf).is_some() {
            let s = |off: u32| -> String {
                let o = off as usize;
                if o == 0 || o >= buf.len() {
                    return String::new();
                }
                let end = buf[o..].iter().position(|&c| c == 0).map(|e| o + e).unwrap_or(buf.len());
                String::from_utf8_lossy(&buf[o..end]).trim().to_string()
            };
            let vendor = s(u32le(&buf, 12));
            let product = s(u32le(&buf, 16));
            d.model = if vendor.is_empty() || product.starts_with(&vendor) { product } else { format!("{vendor} {product}") };
            bus = u32le(&buf, 28);
            d.bus = bus_name(bus);
        }
        let mut geo = [0u8; 256];
        if ioctl(h.0, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut geo).is_some() {
            d.size = u64le(&geo, 24);
        }

        // Temperature reported by the storage stack (works for most NVMe/SATA).
        let mut t = [0u8; 256];
        if ioctl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, &property_query(STORAGE_DEVICE_TEMPERATURE_PROPERTY), &mut t).is_some() {
            let count = u16le(&t, 12);
            if count > 0 {
                let temp = i16::from_le_bytes([t[26], t[27]]);
                if temp > -100 && temp < 200 && temp != 0 {
                    d.temp = Some(temp as f64);
                }
            }
        }

        if bus == 17 {
            nvme_health(h.0, &mut d);
        } else if rw && (bus == 3 || bus == 11) {
            ata_smart(h.0, &mut d);
        }
        out.insert(n, d);
    }
    out
}

/// NVMe SMART / Health Information log page (0x02).
fn nvme_health(h: HANDLE, d: &mut Disk) {
    let mut buf = vec![0u8; 8 + 40 + 512];
    buf[0..4].copy_from_slice(&STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY.to_le_bytes());
    let spec = [3u32, 2, 2, 0, 40, 512]; // NVMe, log page, page 2, sub 0, offset, length
    for (i, v) in spec.iter().enumerate() {
        buf[8 + i * 4..12 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    let input = buf.clone();
    if ioctl(h, IOCTL_STORAGE_QUERY_PROPERTY, &input, &mut buf).is_none() {
        return;
    }
    let off = 8 + u32le(&buf, 8 + 16) as usize;
    if off + 512 > buf.len() {
        return;
    }
    let l = &buf[off..off + 512];
    let warning = l[0];
    let kelvin = u16le(l, 1);
    if kelvin > 200 && kelvin < 400 && d.temp.is_none() {
        d.temp = Some(kelvin as f64 - 273.0);
    }
    let used = l[5] as f64;
    d.health = Some((100.0 - used).max(0.0));
    d.read_total = Some(u128le(l, 32) * 512_000.0);
    d.written = Some(u128le(l, 48) * 512_000.0);
    d.cycles = Some(u128le(l, 112));
    d.hours = Some(u128le(l, 128));
    d.unsafe_shutdowns = Some(u128le(l, 144));
    d.media_errors = Some(u128le(l, 160));
    d.status = Some(if warning != 0 { "Warning" } else if used >= 90.0 { "Caution" } else { "Good" }.into());
}

/// ATA SMART attributes through SMART_RCV_DRIVE_DATA (admin only).
fn ata_smart(h: HANDLE, d: &mut Disk) {
    let mut inp = [0u8; 33];
    inp[0..4].copy_from_slice(&512u32.to_le_bytes());
    inp[4] = 0xD0; // SMART READ DATA
    inp[5] = 1;
    inp[6] = 1;
    inp[7] = 0x4F;
    inp[8] = 0xC2;
    inp[9] = 0xA0;
    inp[10] = 0xB0; // SMART command
    let mut out = vec![0u8; 16 + 512];
    if ioctl(h, SMART_RCV_DRIVE_DATA, &inp, &mut out).is_none() {
        return;
    }
    let data = &out[16..];
    let mut life: Option<f64> = None;
    let mut bad = 0f64;
    for i in 0..30 {
        let a = &data[2 + i * 12..2 + i * 12 + 12];
        let id = a[0];
        if id == 0 {
            continue;
        }
        let cur = a[3] as f64;
        let raw = u64le(&[a[5], a[6], a[7], a[8], a[9], a[10], 0, 0], 0);
        let raw32 = (raw & 0xFFFF_FFFF) as f64;
        match id {
            9 => d.hours = Some(raw32),
            12 => d.cycles = Some(raw32),
            5 => {
                d.reallocated = Some(raw32);
                bad += raw32;
            }
            197 | 198 => bad += raw32,
            190 | 194 => {
                let t = (raw & 0xFF) as f64;
                if t > 0.0 && t < 120.0 && (id == 194 || d.temp.is_none()) {
                    d.temp = Some(t);
                }
            }
            192 => d.unsafe_shutdowns = Some(raw32),
            241 => d.written = Some(raw as f64 * 512.0),
            242 => d.read_total = Some(raw as f64 * 512.0),
            // Remaining-life attributes used by different SSD vendors.
            231 | 177 | 202 | 233 | 169 if life.is_none() && cur <= 100.0 => life = Some(cur),
            _ => {}
        }
    }
    d.health = life;
    d.status = Some(if bad > 0.0 { "Caution" } else { "Good" }.into());
}
