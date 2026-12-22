//! Lists screens and picks the one a panel should live on.

use windows::core::BOOL;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};

#[derive(Clone, Debug)]
pub struct Monitor {
    /// GDI name, e.g. `\\.\DISPLAY2`.
    pub device: String,
    /// Friendly name from EDID, e.g. "DELL U2720Q".
    pub name: String,
    pub number: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub primary: bool,
}

unsafe extern "system" fn enum_cb(hm: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    let list = &mut *(lp.0 as *mut Vec<Monitor>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hm, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
        let r = info.monitorInfo.rcMonitor;
        let device = crate::sensors::from_wide(&info.szDevice);
        let number = device.trim_start_matches(r"\\.\DISPLAY").parse().unwrap_or(0);
        list.push(Monitor {
            name: String::new(),
            number,
            device,
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
            primary: info.monitorInfo.dwFlags & 1 != 0,
        });
    }
    BOOL(1)
}

pub fn list() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_cb), LPARAM(&mut v as *mut _ as isize));
    }
    for (dev, name) in friendly_names() {
        if let Some(m) = v.iter_mut().find(|m| m.device == dev) {
            m.name = name;
        }
    }
    v.sort_by_key(|m| m.number);
    v
}

/// Maps GDI device names to EDID monitor names via the display config API.
fn friendly_names() -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).is_err() {
            return out;
        }
        for p in &paths[..np as usize] {
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut src.header) != 0 {
                continue;
            }
            let mut tgt = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            tgt.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tgt.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            tgt.header.adapterId = p.targetInfo.adapterId;
            tgt.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut tgt.header) != 0 {
                continue;
            }
            out.push((crate::sensors::from_wide(&src.viewGdiDeviceName), crate::sensors::from_wide(&tgt.monitorFriendlyDeviceName)));
        }
    }
    out
}

/// Resolves a panel's `monitor` setting.
pub fn pick<'a>(list: &'a [Monitor], want: &str) -> Option<&'a Monitor> {
    let want = want.trim();
    let lw = want.to_lowercase();
    match lw.as_str() {
        "" | "auto" => list
            .iter()
            .filter(|m| !m.primary)
            .min_by_key(|m| m.w as i64 * m.h as i64)
            .or_else(|| list.iter().find(|m| m.primary)),
        "primary" => list.iter().find(|m| m.primary),
        _ => {
            if let Ok(n) = lw.parse::<u32>() {
                return list.iter().find(|m| m.number == n);
            }
            if let Some((w, h)) = lw.split_once('x').and_then(|(a, b)| Some((a.trim().parse::<i32>().ok()?, b.trim().parse::<i32>().ok()?))) {
                if let Some(m) = list.iter().find(|m| (m.w, m.h) == (w, h) || (m.w, m.h) == (h, w)) {
                    return Some(m);
                }
            }
            list.iter().find(|m| m.device.to_lowercase() == lw || m.name.to_lowercase().contains(&lw))
        }
    }
}
