//! Thin wrapper over Windows Performance Counters (PDH). No driver needed.

use super::wstr;
use windows::core::PCWSTR;
use windows::Win32::System::Performance::*;

const FMT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000); // double, no 100 cap

pub struct Query {
    q: PDH_HQUERY,
}

#[derive(Clone, Copy)]
pub struct Counter(PDH_HCOUNTER);

// PDH handles are plain handles; the query lives on the sensor thread only.
unsafe impl Send for Query {}
unsafe impl Send for Counter {}

impl Query {
    pub fn new() -> Option<Self> {
        let mut q = PDH_HQUERY::default();
        let r = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) };
        (r == 0).then_some(Query { q })
    }

    /// Adds a counter using its English path, e.g. `\Processor Information(_Total)\% Processor Utility`.
    pub fn add(&self, path: &str) -> Option<Counter> {
        let w = wstr(path);
        let mut c = PDH_HCOUNTER::default();
        let r = unsafe { PdhAddEnglishCounterW(self.q, PCWSTR(w.as_ptr()), 0, &mut c) };
        (r == 0).then_some(Counter(c))
    }

    pub fn collect(&self) {
        unsafe {
            PdhCollectQueryData(self.q);
        }
    }

    pub fn value(&self, c: Counter) -> Option<f64> {
        let mut v = PDH_FMT_COUNTERVALUE::default();
        let r = unsafe { PdhGetFormattedCounterValue(c.0, FMT, None, &mut v) };
        if r == 0 && (v.CStatus == 0 || v.CStatus == 1) {
            Some(unsafe { v.Anonymous.doubleValue })
        } else {
            None
        }
    }

    /// Values of a wildcard counter, keyed by instance name.
    pub fn array(&self, c: Counter) -> Vec<(String, f64)> {
        let mut size = 0u32;
        let mut count = 0u32;
        unsafe {
            PdhGetFormattedCounterArrayW(c.0, FMT, &mut size, &mut count, None);
        }
        if size == 0 {
            return Vec::new();
        }
        // Allocate u64s to get 8-byte alignment for the item structs.
        let mut buf = vec![0u64; (size as usize + 7) / 8 + 1];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let r = unsafe { PdhGetFormattedCounterArrayW(c.0, FMT, &mut size, &mut count, Some(items)) };
        if r != 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let it = unsafe { &*items.add(i) };
            if it.FmtValue.CStatus != 0 && it.FmtValue.CStatus != 1 {
                continue;
            }
            let name = unsafe { it.szName.to_string().unwrap_or_default() };
            out.push((name, unsafe { it.FmtValue.Anonymous.doubleValue }));
        }
        out
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.q);
        }
    }
}
