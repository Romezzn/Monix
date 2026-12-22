//! Motherboard sensors from the Super I/O chip, through PawnIO's LpcIO
//! module. Read-only: Monix never writes fan speeds.
//!
//! Supported: Nuvoton NCT6791D-NCT6799D (most ASUS, ASRock and MSI boards
//! since ~2016). Other chips (ITE on Gigabyte, Fintek) are detected and named.
//!
//! Ids: `mb.temp.system`, `mb.temp.cpu`, `mb.temp.aux0`, `mb.fan.cpu`,
//! `mb.fan.sys`, `mb.fan.aux0`, `mb.volt.vcore`, `mb.volt.3vsb`, `mb.chip`...

use super::pawnio::{self, Lib, Module, SharedLock};
use super::{Provider, Sink};
use windows::core::w;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

const SELECT_SLOT: &[u8] = b"ioctl_select_slot\0";
const FIND_BARS: &[u8] = b"ioctl_find_bars\0";
const PIO_INB: &[u8] = b"ioctl_pio_inb\0";
const PIO_OUTB: &[u8] = b"ioctl_pio_outb\0";
const SIO_INW: &[u8] = b"ioctl_superio_inw\0";
const SIO_OUTB: &[u8] = b"ioctl_superio_outb\0";

/// Voltage inputs of the NCT679x (bank 4, 0x80..): (id, label, mV per LSB).
/// AVCC, 3VCC, 3VSB and VBAT have an internal /2 divider.
const VOLTS: [(&str, &str, f64); 15] = [
    ("vcore", "CPU Vcore", 8.0),
    ("vin1", "VIN1", 8.0),
    ("avcc", "AVCC", 16.0),
    ("3vcc", "+3.3V", 16.0),
    ("vin0", "VIN0", 8.0),
    ("vin8", "VIN8", 8.0),
    ("vin4", "VIN4", 8.0),
    ("3vsb", "+3.3V standby", 16.0),
    ("vbat", "CMOS battery", 16.0),
    ("vtt", "VTT", 8.0),
    ("vin5", "VIN5", 8.0),
    ("vin6", "VIN6", 8.0),
    ("vin2", "VIN2", 8.0),
    ("vin3", "VIN3", 8.0),
    ("vin7", "VIN7", 8.0),
];

/// Temperature readouts (bank 4, 0x90..): signed °C.
const TEMPS: [(&str, &str); 7] = [
    ("system", "Motherboard (SYSTIN)"),
    ("cpu", "CPU socket (CPUTIN)"),
    ("aux0", "AUXTIN0"),
    ("aux1", "AUXTIN1"),
    ("aux2", "AUXTIN2"),
    ("aux3", "AUXTIN3"),
    ("aux4", "AUXTIN4"),
];

/// Fan RPM registers (bank 4): high byte index, low byte is the next one.
const FANS: [(&str, &str, u8); 7] = [
    ("sys", "System fan (SYSFAN)", 0xC0),
    ("cpu", "CPU fan", 0xC2),
    ("aux0", "Fan AUX0", 0xC4),
    ("aux1", "Fan AUX1", 0xC6),
    ("aux2", "Fan AUX2", 0xC8),
    ("aux3", "Fan AUX3", 0xCA),
    ("aux4", "Fan AUX4", 0xCE),
];

pub struct SuperIo {
    m: Option<Module>,
    lock: Option<SharedLock>,
    base: u16,
    chip: String,
    board: String,
    fans_seen: [bool; 7],
}

fn nuvoton_name(id: u16) -> Option<&'static str> {
    Some(match id & 0xFFF0 {
        0xC800 => "Nuvoton NCT6791D",
        0xC910 => "Nuvoton NCT6792D",
        0xD120 => "Nuvoton NCT6793D",
        0xD350 => "Nuvoton NCT6795D",
        0xD420 => match id {
            0xD423 => "Nuvoton NCT6796D",
            0xD42A..=0xD42B => "Nuvoton NCT6796D-R",
            _ => "Nuvoton NCT6798D",
        },
        0xD450 => "Nuvoton NCT6797D",
        0xD800 => "Nuvoton NCT6799D",
        0xD590 => "Nuvoton NCT6796D-S",
        0xD5A0 => "Nuvoton NCT6799D-R",
        _ => return None,
    })
}

fn board_name() -> String {
    let get = |name: windows::core::PCWSTR| {
        let mut buf = [0u16; 256];
        let mut len = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"HARDWARE\DESCRIPTION\System\BIOS"), name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)) };
        if r.is_ok() { super::from_wide(&buf) } else { String::new() }
    };
    let (v, p) = (get(w!("BaseBoardManufacturer")), get(w!("BaseBoardProduct")));
    format!("{v} {p}").trim().to_string()
}

impl SuperIo {
    pub fn new(lib: &Lib) -> Self {
        let mut s = SuperIo { m: lib.module(pawnio::LPC_IO).ok(), lock: SharedLock::new(pawnio::ISA_BUS_MUTEX), base: 0, chip: String::new(), board: board_name(), fans_seen: [false; 7] };
        if let (Some(m), Some(lock)) = (&s.m, &s.lock) {
            if let Some((chip, base)) = lock.with(|| detect(m)).flatten() {
                s.chip = chip;
                s.base = base;
            }
        }
        s
    }
}

/// Looks for a Super I/O chip at 0x2E and 0x4E. Returns its name and, for
/// supported chips, the hardware monitor base port.
fn detect(m: &Module) -> Option<(String, u16)> {
    let mut found = None;
    for (slot, port) in [(0u64, 0x2Eu64), (1, 0x4E)] {
        if !m.call0(SELECT_SLOT, &[slot]) {
            continue;
        }
        // Nuvoton / Winbond / Fintek: enter config mode with 0x87 0x87.
        m.call0(PIO_OUTB, &[port, 0x87]);
        m.call0(PIO_OUTB, &[port, 0x87]);
        let id = m.call1(SIO_INW, &[0x20]).unwrap_or(0xFFFF) as u16;
        if let Some(name) = nuvoton_name(id).map(|n| format!("{n} (ID {id:04X})")) {
            m.call0(SIO_OUTB, &[0x07, 0x0B]); // logical device: hardware monitor
            let base = (m.call1(SIO_INW, &[0x60]).unwrap_or(0) as u16) & 0xFFF8;
            m.call0(FIND_BARS, &[]); // lets the module allow access to that port
            m.call0(PIO_OUTB, &[port, 0xAA]);
            if base >= 0x100 && base != 0xFFF8 {
                return Some((name, base));
            }
            found = Some((name, 0));
            continue;
        }
        m.call0(PIO_OUTB, &[port, 0xAA]);
        // ITE: 0x87 0x01 0x55 0x55/0xAA.
        for b in [0x87, 0x01, 0x55, if port == 0x2E { 0x55 } else { 0xAA }] {
            m.call0(PIO_OUTB, &[port, b]);
        }
        let id = m.call1(SIO_INW, &[0x20]).unwrap_or(0xFFFF) as u16;
        if id >> 12 == 0x8 && id != 0xFFFF {
            found.get_or_insert((format!("ITE IT{id:04X} (not supported yet)"), 0));
        }
        m.call0(SIO_OUTB, &[0x02, 0x02]); // ITE exit
    }
    found
}

impl SuperIo {
    /// Reads registers of one bank: select the bank once, then each index.
    fn read_bank(m: &Module, base: u16, bank: u8, idx: &[u8]) -> Vec<Option<u8>> {
        let (addr, data) = ((base + 5) as u64, (base + 6) as u64);
        m.call0(PIO_OUTB, &[addr, 0x4E]);
        m.call0(PIO_OUTB, &[data, bank as u64]);
        idx.iter()
            .map(|&i| {
                m.call0(PIO_OUTB, &[addr, i as u64]);
                m.call1(PIO_INB, &[data]).map(|v| v as u8)
            })
            .collect()
    }
}

impl Provider for SuperIo {
    fn update(&mut self, _tick: u64, out: &mut Sink) {
        const G: &str = "Motherboard";
        if !self.board.is_empty() {
            out.text("mb.name", "Motherboard", G, self.board.clone());
        }
        out.text("mb.chip", "Sensor chip", G, if self.chip.is_empty() { "Not detected".into() } else { self.chip.clone() });
        let (Some(m), Some(lock)) = (&self.m, &self.lock) else { return };
        if self.base == 0 {
            return;
        }
        let base = self.base;
        let mut idx: Vec<u8> = (0x80..=0x8E).collect();
        idx.extend(0x90..=0x96);
        for f in FANS {
            idx.push(f.2);
            idx.push(f.2 + 1);
        }
        let Some(vals) = lock.with(|| Self::read_bank(m, base, 4, &idx)) else { return };
        for (i, (id, label, mv)) in VOLTS.iter().enumerate() {
            if let Some(v) = vals[i] {
                if v != 0 && v != 0xFF {
                    out.num(&format!("mb.volt.{id}"), label, G, "V", v as f64 * mv / 1000.0);
                }
            }
        }
        for (i, (id, label)) in TEMPS.iter().enumerate() {
            if let Some(v) = vals[15 + i] {
                let t = v as i8 as f64;
                // Unconnected thermistor inputs read garbage (often < 10 °C).
                if t >= 10.0 && t < 115.0 {
                    out.num(&format!("mb.temp.{id}"), label, G, "°C", t);
                }
            }
        }
        for (i, (id, label, _)) in FANS.iter().enumerate() {
            let (Some(hi), Some(lo)) = (vals[22 + i * 2], vals[23 + i * 2]) else { continue };
            let rpm = ((hi as u16) << 8 | lo as u16) as f64;
            if rpm > 0.0 && rpm < 20000.0 {
                self.fans_seen[i] = true;
            }
            // Fans that never spun are left out (empty headers).
            if self.fans_seen[i] && rpm < 20000.0 {
                out.num(&format!("mb.fan.{id}"), label, G, "RPM", rpm);
            }
        }
    }
}
