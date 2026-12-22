//! Network throughput per physical adapter (GetIfTable2).
//!
//! Ids: `net.total.down`, `net.main.up` (busiest adapter), `net.<slug>.down`...

use super::{slug, Provider, Sink};
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

pub struct Net {
    last: HashMap<u64, (u64, u64)>,
    last_t: Option<Instant>,
}

impl Net {
    pub fn new() -> Self {
        Net { last: HashMap::new(), last_t: None }
    }
}

struct Iface {
    luid: u64,
    name: String,
    desc: String,
    rx: u64,
    tx: u64,
    speed: u64,
}

fn interfaces() -> Vec<Iface> {
    let mut out = Vec::new();
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
        return out;
    }
    unsafe {
        let t = &*table;
        let rows = std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize);
        for r in rows {
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            let hardware = flags & 0x01 != 0;
            let filter = flags & 0x02 != 0;
            if !hardware || filter || r.OperStatus != IfOperStatusUp {
                continue;
            }
            out.push(Iface {
                luid: r.InterfaceLuid.Value,
                name: super::from_wide(&r.Alias),
                desc: super::from_wide(&r.Description),
                rx: r.InOctets,
                tx: r.OutOctets,
                speed: r.ReceiveLinkSpeed,
            });
        }
        FreeMibTable(table as *const _);
    }
    out
}

impl Provider for Net {
    fn update(&mut self, _tick: u64, out: &mut Sink) {
        const G: &str = "Network";
        let now = Instant::now();
        let dt = self.last_t.map(|t| now.duration_since(t).as_secs_f64()).unwrap_or(0.0);
        self.last_t = Some(now);

        let list = interfaces();
        let (mut tot_down, mut tot_up, mut tot_rx, mut tot_tx) = (0.0, 0.0, 0u64, 0u64);
        let mut busiest: Option<(f64, String)> = None;
        let mut seen_slugs: HashMap<String, u32> = HashMap::new();
        let mut next = HashMap::new();
        for i in &list {
            let (down, up) = match self.last.get(&i.luid) {
                Some(&(rx, tx)) if dt > 0.0 => (i.rx.saturating_sub(rx) as f64 / dt, i.tx.saturating_sub(tx) as f64 / dt),
                _ => (0.0, 0.0),
            };
            next.insert(i.luid, (i.rx, i.tx));
            let mut s = slug(&i.name);
            let n = seen_slugs.entry(s.clone()).or_insert(0);
            *n += 1;
            if *n > 1 {
                s = format!("{s}_{n}");
            }
            let p = format!("net.{s}");
            out.text(&format!("{p}.name"), &format!("{} name", i.name), G, i.name.clone());
            out.text(&format!("{p}.adapter"), &format!("{} adapter", i.name), G, i.desc.clone());
            out.num(&format!("{p}.down"), &format!("{} download", i.name), G, "B/s", down);
            out.num(&format!("{p}.up"), &format!("{} upload", i.name), G, "B/s", up);
            out.num(&format!("{p}.total_down"), &format!("{} downloaded", i.name), G, "B", i.rx as f64);
            out.num(&format!("{p}.total_up"), &format!("{} uploaded", i.name), G, "B", i.tx as f64);
            if i.speed > 0 && i.speed != u64::MAX {
                out.num(&format!("{p}.link"), &format!("{} link speed", i.name), G, "Mbps", i.speed as f64 / 1e6);
            }
            tot_down += down;
            tot_up += up;
            tot_rx += i.rx;
            tot_tx += i.tx;
            let traffic = (i.rx + i.tx) as f64;
            if busiest.as_ref().map_or(true, |b| traffic > b.0) {
                busiest = Some((traffic, p.clone()));
            }
        }
        self.last = next;
        out.num("net.total.down", "Total download", G, "B/s", tot_down);
        out.num("net.total.up", "Total upload", G, "B/s", tot_up);
        out.num("net.total.total_down", "Total downloaded", G, "B", tot_rx as f64);
        out.num("net.total.total_up", "Total uploaded", G, "B", tot_tx as f64);
        // `net.main.*` mirrors the adapter with the most traffic: themes stay portable.
        if let Some((_, p)) = busiest {
            for (k, unit) in [("down", "B/s"), ("up", "B/s"), ("total_down", "B"), ("total_up", "B")] {
                let v = out_get(out, &format!("{p}.{k}"));
                out.num(&format!("net.main.{k}"), &format!("Main adapter {k}"), G, unit, v);
            }
            let name = list.iter().find(|i| p.ends_with(&slug(&i.name))).map(|i| i.name.clone()).unwrap_or_default();
            out.text("net.main.name", "Main adapter name", G, name);
        }
    }
}

fn out_get(out: &mut Sink, id: &str) -> f64 {
    out.peek(id).unwrap_or(0.0)
}
