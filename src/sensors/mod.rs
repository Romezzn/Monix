//! Sensor model, the background polling thread and value formatting.
//!
//! Every sensor has a stable, theme-friendly id such as `cpu.load`,
//! `gpu0.temp`, `vol.c.free` or `disk0.health`. Providers publish values into
//! a [`Sink`] once per tick; the hub keeps a short history for graphs.

pub mod cpu_temp;
pub mod disk;
pub mod fps;
pub mod gpu;
pub mod net;
pub mod pawnio;
pub mod pdh;
pub mod superio;
pub mod system;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

/// Samples kept per numeric sensor (for graphs).
pub const HISTORY: usize = 600;

#[derive(Clone, Debug)]
pub enum Val {
    Num(f64),
    Text(String),
}

#[derive(Clone, Debug)]
pub struct Sensor {
    pub id: String,
    pub name: String,
    pub group: String,
    pub unit: &'static str,
    pub val: Val,
    /// Text value as the provider wrote it (English), before translation.
    pub raw: String,
    pub hist: VecDeque<f32>,
    seen: bool,
    name_en: String,
    group_en: String,
    lang: u8,
}

thread_local! {
    /// How far this thread is on the way from the previous readings to the
    /// newest: (numbers, graphs), 0..1. Always 1 unless an animated panel is
    /// drawing, so everyone else gets exact values.
    static GLIDE: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((1.0, 1.0)) };
    /// Written numbers: readings averaged in each one, and how many readings
    /// ago it was last changed. (1, 0) writes every reading as it is.
    static HOLD: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((1, 0)) };
}

/// Written numbers change every `beat` readings and stay put in between.
pub fn set_hold(beat: usize, tick: u64) {
    let beat = beat.max(1);
    HOLD.set((beat, (tick % beat as u64) as usize));
}

pub fn set_glide(numbers: f32, graphs: f32) {
    GLIDE.set((numbers, graphs));
}

/// Position of graphs between two readings.
pub fn graph_glide() -> f32 {
    GLIDE.get().1
}

impl Sensor {
    pub fn num(&self) -> Option<f64> {
        match self.val {
            Val::Num(v) => {
                let k = GLIDE.get().0 as f64;
                match self.hist.len().checked_sub(2).and_then(|i| self.hist.get(i)) {
                    Some(&old) if k < 1.0 => Some(old as f64 + (v - old as f64) * k),
                    _ => Some(v),
                }
            }
            Val::Text(_) => None,
        }
    }

    /// The value to write: like `num`, but steady enough to read.
    fn written(&self, v: f64) -> f64 {
        let (beat, ago) = HOLD.get();
        let end = self.hist.len().saturating_sub(ago);
        if beat < 2 || end == 0 {
            return v;
        }
        let n = beat.min(end);
        self.hist.range(end - n..end).map(|&x| x as f64).sum::<f64>() / n as f64
    }

    /// Formats the value with automatic scaling and its unit.
    pub fn format(&self, opts: &FmtOpts) -> String {
        match &self.val {
            Val::Text(t) if opts.short => short_name(t),
            Val::Text(t) => t.clone(),
            Val::Num(v) => format_num(self.written(*v), self.unit, opts),
        }
    }
}

/// Options parsed from a template spec such as `{vol.c.free:G,.1,nounit}`.
#[derive(Default, Clone, Debug)]
pub struct FmtOpts {
    pub decimals: Option<usize>,
    pub unit: bool,      // only the unit
    pub nounit: bool,    // only the number
    pub scale: Option<char>, // force K/M/G/T for byte units
    pub raw: bool,
    pub short: bool, // names without the brand: "RTX 4090"
}

impl FmtOpts {
    pub fn parse(spec: &str) -> Self {
        let mut o = FmtOpts::default();
        for tok in spec.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            match tok {
                "unit" => o.unit = true,
                "nounit" | "value" => o.nounit = true,
                "raw" => o.raw = true,
                "short" => o.short = true,
                "K" | "M" | "G" | "T" | "B" => o.scale = tok.chars().next(),
                t if t.starts_with('.') => o.decimals = t[1..].parse().ok(),
                t if t.chars().all(|c| c.is_ascii_digit()) => o.decimals = t.parse().ok(),
                _ => {}
            }
        }
        o
    }
}

pub fn format_num(v: f64, unit: &str, o: &FmtOpts) -> String {
    if o.raw {
        return trim_num(v, o.decimals.unwrap_or(2));
    }
    let (val, u, dec): (f64, String, usize) = match unit {
        "B" | "B/s" => {
            let suffix = if unit == "B/s" { "/s" } else { "" };
            let units = ['B', 'K', 'M', 'G', 'T', 'P'];
            let idx = match o.scale {
                Some(c) => units.iter().position(|&u| u == c).unwrap_or(0),
                None => {
                    let mut i = 0;
                    let mut x = v.abs();
                    while x >= 1000.0 && i < units.len() - 1 {
                        x /= 1024.0;
                        i += 1;
                    }
                    i
                }
            };
            let scaled = v / 1024f64.powi(idx as i32);
            let name = if idx == 0 { "B".to_string() } else { format!("{}B", units[idx]) };
            let dec = if idx == 0 { 0 } else if scaled >= 100.0 { 0 } else if scaled >= 10.0 { 1 } else { 2 };
            (scaled, format!("{name}{suffix}"), dec)
        }
        "MHz" if o.scale == Some('G') => (v / 1000.0, "GHz".into(), 1),
        "s" => {
            if o.nounit || o.decimals.is_some() {
                (v, "s".into(), 0)
            } else {
                return format_duration(v);
            }
        }
        "%" | "°C" | "FPS" | "MHz" | "RPM" | "h" | "" | "Mbps" => (v, unit.into(), 0),
        "W" => (v, unit.into(), 1),
        "V" => (v, unit.into(), 3),
        _ => (v, unit.into(), 1),
    };
    let dec = o.decimals.unwrap_or(dec);
    if o.unit {
        return u;
    }
    let n = format!("{:.*}", dec, val);
    if o.nounit || u.is_empty() {
        n
    } else if u == "%" || u == "°C" {
        format!("{n}{u}")
    } else {
        format!("{n} {u}")
    }
}

fn trim_num(v: f64, dec: usize) -> String {
    format!("{:.*}", dec, v)
}

fn format_duration(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (d, h, m) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60);
    if d > 0 {
        format!("{d}d {h}h {m}m")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m {}s", s % 60)
    }
}

/// "Intel(R) Core(TM) i9-14900KF" → "i9-14900KF", "NVIDIA GeForce RTX 4090" → "RTX 4090".
fn short_name(name: &str) -> String {
    let name = name.replace("(R)", "").replace("(TM)", "");
    let name = name.split(" @ ").next().unwrap_or("");
    let skip = ["Intel", "AMD", "NVIDIA", "Core", "GeForce", "Radeon", "CPU", "GPU", "Graphics", "Processor"];
    let cores = |w: &str| w.ends_with("-Core");
    let short: Vec<&str> = name.split_whitespace().filter(|w| !skip.contains(w) && !cores(w)).collect();
    if short.is_empty() { name.trim().to_string() } else { short.join(" ") }
}

/// The shared table of sensors.
#[derive(Default, Clone)]
pub struct Snapshot {
    pub list: Vec<Sensor>,
    index: HashMap<String, usize>,
    pub tick: u64,
    /// When these readings were published, and seconds since the ones before.
    pub at: Option<Instant>,
    pub every: f32,
}

impl Snapshot {
    /// Replaces readings with sample ones (id → value or list of values), for theme previews.
    pub fn sample(&mut self, values: &HashMap<String, serde_json::Value>) {
        for (id, v) in values {
            let unit = if id.ends_with("temp") { "°C" } else if id.ends_with("power") { "W" } else { "" };
            let hist: Vec<f64> = match v {
                serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_f64()).collect(),
                _ => v.as_f64().into_iter().collect(),
            };
            let Some(&last) = hist.last() else { continue };
            let mut sink = Sink { snap: self };
            let s = sink.entry(id, id, "", unit);
            s.val = Val::Num(last);
            s.hist = hist.iter().map(|&x| x as f32).collect();
        }
    }

    pub fn get(&self, id: &str) -> Option<&Sensor> {
        self.index.get(id).map(|&i| &self.list[i])
    }
}

/// Where providers write their readings.
pub struct Sink<'a> {
    snap: &'a mut Snapshot,
}

impl Sink<'_> {
    pub fn num(&mut self, id: &str, name: &str, group: &str, unit: &'static str, v: f64) {
        if !v.is_finite() {
            return;
        }
        let s = self.entry(id, name, group, unit);
        s.val = Val::Num(v);
        if s.hist.len() >= HISTORY {
            s.hist.pop_front();
        }
        s.hist.push_back(v as f32);
    }

    pub fn text(&mut self, id: &str, name: &str, group: &str, v: impl Into<String>) {
        let v = v.into();
        let fresh = self.snap.get(id).map_or(true, |s| s.lang != crate::i18n::generation() || s.raw != v || !matches!(s.val, Val::Text(_)));
        let s = self.entry(id, name, group, "");
        if fresh {
            s.val = Val::Text(crate::i18n::text(&v));
            s.raw = v;
        }
    }

    /// Current numeric value of a sensor already written this tick.
    pub fn peek(&self, id: &str) -> Option<f64> {
        self.snap.get(id).and_then(|s| s.num())
    }

    fn entry(&mut self, id: &str, name: &str, group: &str, unit: &'static str) -> &mut Sensor {
        let i = match self.snap.index.get(id) {
            Some(&i) => i,
            None => {
                self.snap.list.push(Sensor {
                    id: id.to_string(),
                    name: String::new(),
                    group: String::new(),
                    unit,
                    val: Val::Num(0.0),
                    raw: String::new(),
                    hist: VecDeque::new(),
                    seen: true,
                    name_en: String::new(),
                    group_en: String::new(),
                    lang: u8::MAX,
                });
                let i = self.snap.list.len() - 1;
                self.snap.index.insert(id.to_string(), i);
                i
            }
        };
        let s = &mut self.snap.list[i];
        s.seen = true;
        let lang = crate::i18n::generation();
        if s.lang != lang || s.name_en != name || s.group_en != group {
            s.name = crate::i18n::text(name);
            s.group = crate::i18n::text(group);
            s.name_en = name.to_string();
            s.group_en = group.to_string();
            s.lang = lang;
        }
        s
    }
}

pub trait Provider: Send {
    fn update(&mut self, tick: u64, out: &mut Sink);
}

pub type Shared = Arc<RwLock<Snapshot>>;

/// Starts the polling thread. `notify` is called after every tick.
pub fn start(interval: Arc<std::sync::atomic::AtomicU64>, notify: impl Fn() + Send + 'static) -> Shared {
    let shared: Shared = Arc::new(RwLock::new(Snapshot::default()));
    let out = shared.clone();
    std::thread::Builder::new()
        .name("sensors".into())
        .spawn(move || {
            let mut providers: Vec<Box<dyn Provider>> = Vec::new();
            providers.push(Box::new(system::System::new()));
            providers.push(Box::new(net::Net::new()));
            providers.push(Box::new(disk::Disks::new()));
            providers.push(Box::new(gpu::Gpus::new()));
            if let Some(f) = fps::Fps::new() {
                providers.push(Box::new(f));
            }
            // Driver-level sensors (CPU temperatures, motherboard) via PawnIO.
            let status = if !pawnio::installed() {
                pawnio::Status::NotInstalled
            } else if !pawnio::is_elevated() {
                pawnio::Status::NeedsAdmin
            } else if let Some(lib) = pawnio::Lib::load() {
                let mut errors = Vec::new();
                if let Err(e) = pawnio::start_driver() {
                    errors.push(e);
                }
                match cpu_temp::CpuTemps::new(&lib) {
                    Ok(c) => providers.push(Box::new(c)),
                    Err(e) => errors.push(e),
                }
                providers.push(Box::new(superio::SuperIo::new(&lib)));
                if errors.is_empty() { pawnio::Status::Active } else { pawnio::Status::Error(errors.join("; ")) }
            } else {
                pawnio::Status::NotInstalled
            };
            providers.push(Box::new(PawnStatus(status)));
            let mut tick = 0u64;
            let mut snap = Snapshot::default();
            loop {
                let start = Instant::now();
                {
                    // Slow readings (disks, drivers) happen on a private copy:
                    // whoever is drawing never waits for them.
                    for s in snap.list.iter_mut() {
                        s.seen = false;
                    }
                    let mut sink = Sink { snap: &mut snap };
                    for p in providers.iter_mut() {
                        p.update(tick, &mut sink);
                    }
                    // Drop sensors that disappeared (unplugged drive, adapter down...)
                    if snap.list.iter().any(|s| !s.seen) {
                        snap.list.retain(|s| s.seen);
                        let idx = snap.list.iter().enumerate().map(|(i, s)| (s.id.clone(), i)).collect();
                        snap.index = idx;
                    }
                    snap.tick = tick;
                    let now = Instant::now();
                    snap.every = snap.at.map_or(0.0, |t| (now - t).as_secs_f32());
                    snap.at = Some(now);
                    let ready = snap.clone();
                    let old = std::mem::replace(&mut *out.write().unwrap(), ready);
                    drop(old);
                }
                notify();
                tick += 1;
                let ms = interval.load(std::sync::atomic::Ordering::Relaxed).clamp(100, 60_000);
                let wait = Duration::from_millis(ms).saturating_sub(start.elapsed());
                std::thread::sleep(wait);
            }
        })
        .expect("sensor thread");
    shared
}

struct PawnStatus(pawnio::Status);

impl Provider for PawnStatus {
    fn update(&mut self, _tick: u64, out: &mut Sink) {
        out.text("pawnio.status", "Driver sensors (PawnIO)", "System", self.0.text());
    }
}

/// Turns any label into an id fragment: "Ethernet 2" -> "ethernet_2".
pub fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ö' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ü' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            o.push(c.to_ascii_lowercase());
        } else if !o.ends_with('_') && !o.is_empty() {
            o.push('_');
        }
    }
    o.trim_end_matches('_').to_string()
}

pub fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_glide_between_readings() {
        let mut snap = Snapshot::default();
        let mut sink = Sink { snap: &mut snap };
        sink.num("a", "a", "", "%", 20.0);
        set_glide(0.0, 0.0);
        assert_eq!(snap.get("a").unwrap().num(), Some(20.0)); // nothing before it
        Sink { snap: &mut snap }.num("a", "a", "", "%", 60.0);
        let a = snap.get("a").unwrap();
        assert_eq!(a.num(), Some(20.0));
        set_glide(0.5, 0.5);
        assert_eq!(a.num(), Some(40.0));
        assert_eq!(a.format(&FmtOpts::default()), "60%"); // text never glides
        set_glide(1.0, 1.0);
        assert_eq!(a.num(), Some(60.0));
    }

    #[test]
    fn written_numbers_hold_still() {
        let mut snap = Snapshot::default();
        let mut seen = Vec::new();
        for (tick, v) in [10.0, 20.0, 50.0, 70.0, 90.0].into_iter().enumerate() {
            Sink { snap: &mut snap }.num("a", "a", "", "%", v);
            set_hold(2, tick as u64);
            seen.push(snap.get("a").unwrap().format(&FmtOpts::default()));
        }
        set_hold(1, 0);
        assert_eq!(seen, ["10%", "10%", "35%", "35%", "80%"]);
        assert_eq!(snap.get("a").unwrap().format(&FmtOpts::default()), "90%");
        assert_eq!(format_num(5258.0, "MHz", &FmtOpts::parse("G")), "5.3 GHz");
    }

    #[test]
    fn short_names() {
        for (a, b) in [
            ("Intel(R) Core(TM) i9-14900KF", "i9-14900KF"),
            ("NVIDIA GeForce RTX 4090", "RTX 4090"),
            ("AMD Ryzen 9 7950X 16-Core Processor", "Ryzen 9 7950X"),
            ("AMD Radeon RX 7900 XTX", "RX 7900 XTX"),
            ("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", "i7-8700K"),
        ] {
            assert_eq!(short_name(a), b);
        }
    }
}
