//! Runtime binding to PawnIO (https://pawnio.eu), a signed driver that runs
//! small sandboxed modules. Monix uses read-only access: CPU MSRs and the
//! motherboard's Super I/O sensor chip. Requires administrator rights.
//!
//! The module blobs in `src/pawnio/` come unmodified from PawnIO.Modules
//! (LGPL-2.1, https://github.com/namazso/PawnIO.Modules).

use std::ffi::c_void;
use windows::core::{s, w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenMutexW, OpenProcessToken, ReleaseMutex, WaitForSingleObject, SYNCHRONIZATION_SYNCHRONIZE};

pub const INTEL_MSR: &[u8] = include_bytes!("../pawnio/IntelMSR.bin");
pub const AMD_FAMILY17: &[u8] = include_bytes!("../pawnio/AMDFamily17.bin");
pub const LPC_IO: &[u8] = include_bytes!("../pawnio/LpcIO.bin");

type FnOpen = unsafe extern "system" fn(*mut HANDLE) -> i32;
type FnLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type FnExec = unsafe extern "system" fn(HANDLE, PCSTR, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type FnClose = unsafe extern "system" fn(HANDLE) -> i32;

#[derive(Clone, Copy)]
pub struct Lib {
    open: FnOpen,
    load: FnLoad,
    exec: FnExec,
    close: FnClose,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    NotInstalled,
    NeedsAdmin,
    Active,
    Error(String),
}

impl Status {
    pub fn text(&self) -> String {
        match self {
            Status::NotInstalled => "PawnIO not installed".into(),
            Status::NeedsAdmin => "Run Monix as administrator".into(),
            Status::Active => "Active".into(),
            Status::Error(e) => format!("Error: {e}"),
        }
    }
}

/// The PawnIO service is demand-start: start it if it isn't running (admin).
pub fn start_driver() -> Result<(), String> {
    use windows::Win32::System::Services::*;
    unsafe {
        let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(|e| format!("service manager: {e}"))?;
        let svc = OpenServiceW(scm, w!("PawnIO"), SERVICE_START | SERVICE_QUERY_STATUS);
        let r = match svc {
            Err(e) => Err(format!("PawnIO service: {e}")),
            Ok(svc) => {
                let mut st = SERVICE_STATUS::default();
                let _ = QueryServiceStatus(svc, &mut st);
                let r = if st.dwCurrentState == SERVICE_RUNNING {
                    Ok(())
                } else {
                    match StartServiceW(svc, None) {
                        Ok(_) => Ok(()),
                        // 1056 = already running
                        Err(e) if e.code().0 as u32 & 0xFFFF == 1056 => Ok(()),
                        Err(e) => Err(format!("starting PawnIO driver: {e}")),
                    }
                };
                // Give it a moment to come up.
                for _ in 0..20 {
                    let _ = QueryServiceStatus(svc, &mut st);
                    if st.dwCurrentState == SERVICE_RUNNING {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                let _ = CloseServiceHandle(svc);
                r
            }
        };
        let _ = CloseServiceHandle(scm);
        r
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(token, TokenElevation, Some(&mut e as *mut _ as *mut c_void), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len).is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

/// Is the PawnIO driver installed? (Does not need admin.)
pub fn installed() -> bool {
    library_path().map(|p| std::path::Path::new(&p).is_file()).unwrap_or(false)
}

fn library_path() -> Option<String> {
    let mut buf = [0u16; 520];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO"),
            w!("InstallLocation"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    let dir = if r.is_ok() && buf[0] != 0 {
        super::from_wide(&buf)
    } else {
        format!(r"{}\PawnIO", std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into()))
    };
    Some(format!(r"{}\PawnIOLib.dll", dir.trim_end_matches('\\')))
}

impl Lib {
    pub fn load() -> Option<Lib> {
        let path = library_path()?;
        let wp: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let lib: HMODULE = LoadLibraryW(PCWSTR(wp.as_ptr())).ok()?;
            let f = |n: PCSTR| GetProcAddress(lib, n);
            Some(Lib {
                open: std::mem::transmute(f(s!("pawnio_open"))?),
                load: std::mem::transmute(f(s!("pawnio_load"))?),
                exec: std::mem::transmute(f(s!("pawnio_execute"))?),
                close: std::mem::transmute(f(s!("pawnio_close"))?),
            })
        }
    }

    /// Opens an executor and loads one module into it.
    pub fn module(&self, blob: &[u8]) -> Result<Module, i32> {
        let mut h = HANDLE::default();
        let r = unsafe { (self.open)(&mut h) };
        if r < 0 {
            return Err(r);
        }
        let r = unsafe { (self.load)(h, blob.as_ptr(), blob.len()) };
        if r < 0 {
            unsafe {
                (self.close)(h);
            }
            return Err(r);
        }
        Ok(Module { lib: *self, h })
    }
}

pub struct Module {
    lib: Lib,
    h: HANDLE,
}

// Executor handles are used from the sensor thread only.
unsafe impl Send for Module {}

impl Module {
    /// Runs `name` (a NUL-terminated byte string) with `input`; returns `out_len` values.
    pub fn call(&self, name: &[u8], input: &[u64], out_len: usize) -> Option<Vec<u64>> {
        debug_assert!(name.ends_with(&[0]));
        let mut out = vec![0u64; out_len];
        let mut ret = 0usize;
        let r = unsafe {
            (self.lib.exec)(self.h, PCSTR(name.as_ptr()), input.as_ptr(), input.len(), out.as_mut_ptr(), out.len(), &mut ret)
        };
        (r >= 0).then_some(out)
    }

    pub fn call1(&self, name: &[u8], input: &[u64]) -> Option<u64> {
        self.call(name, input, 1).map(|v| v[0])
    }

    pub fn call0(&self, name: &[u8], input: &[u64]) -> bool {
        self.call(name, input, 0).is_some()
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            (self.lib.close)(self.h);
        }
    }
}

/// Global named mutexes shared by hardware monitoring tools (HWiNFO,
/// LibreHardwareMonitor, FanControl...) so they don't talk to the same chip
/// at the same time.
pub struct SharedLock(HANDLE);

unsafe impl Send for SharedLock {}

impl SharedLock {
    pub fn new(name: PCWSTR) -> Option<Self> {
        unsafe {
            CreateMutexW(None, false, name)
                .or_else(|_| OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, name))
                .ok()
                .map(SharedLock)
        }
    }

    /// Runs `f` while holding the lock (waits up to 100 ms, then gives up).
    pub fn with<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        unsafe {
            let r = WaitForSingleObject(self.0, 100);
            if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
                return None;
            }
            let v = f();
            let _ = ReleaseMutex(self.0);
            Some(v)
        }
    }
}

impl Drop for SharedLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub const ISA_BUS_MUTEX: PCWSTR = w!(r"Global\Access_ISABUS.HTP.Method");
pub const PCI_MUTEX: PCWSTR = w!(r"Global\Access_PCI");
