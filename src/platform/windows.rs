//! Windows implementation: process handles, memory reads, elevation.
//!
//! Uses a minimal, hand-written FFI surface (kernel32 / advapi32 / shell32 /
//! psapi) instead of a heavyweight bindings crate — the ABI of these functions
//! has been stable since Windows XP.

#![cfg(windows)]

use super::MemRegion;
use anyhow::{bail, Result};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

// --- constants -------------------------------------------------------------

const PROCESS_VM_READ: u32 = 0x0010;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_ELEVATION_CLASS: u32 = 20;
const SW_SHOWNORMAL: i32 = 1;

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_GUARD: u32 = 0x100;
const MEM_COMMIT: u32 = 0x1000;
const MEM_PRIVATE: u32 = 0x20000;
const MEM_MAPPED: u32 = 0x40000;
const MEM_IMAGE: u32 = 0x1000000;

#[cfg(target_pointer_width = "64")]
const USER_SPACE_MAX: u64 = 0x0000_7FFF_FFFF_FFFF;
#[cfg(not(target_pointer_width = "64"))]
const USER_SPACE_MAX: u64 = 0x7FFF_FFFF;

// --- FFI ------------------------------------------------------------------

#[repr(C)]
struct MemoryBasicInformation {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    // On x64 the SDK inserts PartitionId (u16) + padding here; Rust's natural
    // alignment for the following `usize` reproduces exactly that layout.
    region_size: usize,
    state: u32,
    protect: u32,
    type_: u32,
}

#[repr(C)]
struct TokenElevation {
    token_is_elevated: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
    fn ReadProcessMemory(
        process: *mut c_void,
        base_address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        bytes_read: *mut usize,
    ) -> i32;
    fn VirtualQueryEx(
        process: *mut c_void,
        address: *const c_void,
        info: *mut MemoryBasicInformation,
        length: usize,
    ) -> usize;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn GetCurrentProcess() -> *mut c_void;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(
        process: *mut c_void,
        desired_access: u32,
        token: *mut *mut c_void,
    ) -> i32;
    fn GetTokenInformation(
        token: *mut c_void,
        info_class: u32,
        info: *mut c_void,
        info_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut c_void,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_cmd: i32,
    ) -> *mut c_void;
}

#[link(name = "psapi")]
extern "system" {
    fn GetMappedFileNameW(
        process: *mut c_void,
        address: *const c_void,
        filename: *mut u16,
        size: u32,
    ) -> u32;
}

// --- process handle -------------------------------------------------------

/// Read handle to a remote process. The raw handle is stored as `usize` so the
/// wrapper can move freely between worker threads.
#[allow(dead_code)]
pub struct ProcHandle {
    pub pid: u32,
    handle: usize,
}

unsafe impl Send for ProcHandle {}

impl ProcHandle {
    pub fn open(pid: u32) -> Result<Self> {
        unsafe {
            let access = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
            let handle = OpenProcess(access, 0, pid);
            if handle.is_null() {
                let err = GetLastError();
                bail!(
                    "OpenProcess(pid={pid}) failed: Win32 error {err}{}",
                    if err == 5 {
                        " (access denied - run MemForge as administrator)"
                    } else {
                        ""
                    }
                );
            }
            Ok(Self { pid, handle: handle as usize })
        }
    }

    /// Read up to `buf.len()` bytes at `addr`. Returns bytes read.
    pub fn read(&self, addr: u64, buf: &mut [u8]) -> Result<usize> {
        let mut read: usize = 0;
        let ok = unsafe {
            ReadProcessMemory(
                self.handle as *mut c_void,
                addr as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                &mut read,
            )
        };
        if ok == 0 && read == 0 {
            let err = unsafe { GetLastError() };
            bail!("ReadProcessMemory(0x{addr:x}) failed: Win32 error {err}");
        }
        Ok(read)
    }

    fn raw(&self) -> *mut c_void {
        self.handle as *mut c_void
    }
}

impl Drop for ProcHandle {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe { CloseHandle(self.handle as *mut c_void) };
        }
    }
}

// --- elevation ------------------------------------------------------------

/// Check whether the current token is elevated (UAC "Run as administrator").
pub fn is_elevated() -> bool {
    unsafe {
        let mut token: *mut c_void = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TokenElevation { token_is_elevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            &mut elevation as *mut _ as *mut c_void,
            std::mem::size_of::<TokenElevation>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.token_is_elevated != 0
    }
}

/// Re-launch the current binary elevated via UAC (`runas` verb).
pub fn relaunch_elevated(exe: &Path, extra_args: &[String]) -> Result<bool> {
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let params = extra_args.join(" ");
    let params_w: Vec<u16> = if params.is_empty() {
        Vec::new()
    } else {
        // ShellExecuteW needs a NUL-terminated string when present.
        std::ffi::OsStr::new(&params)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let verb: Vec<u16> = std::ffi::OsStr::new("runas")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let params_ptr = if params_w.is_empty() {
        std::ptr::null()
    } else {
        params_w.as_ptr()
    };
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            exe_w.as_ptr(),
            params_ptr,
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value <= 32 on failure.
    let code = result as usize;
    if code <= 32 {
        if code == 1223 {
            // ERROR_CANCELLED - the user declined the UAC prompt.
            bail!("elevation cancelled by the user");
        }
        bail!("ShellExecuteW failed with code {code}");
    }
    Ok(true)
}

// --- memory regions -------------------------------------------------------

fn protect_to_flags(protect: u32) -> (bool, bool, bool, bool) {
    let base = protect & 0xFF;
    let guard = protect & PAGE_GUARD != 0;
    let noaccess = base == PAGE_NOACCESS;
    let readable = !noaccess
        && matches!(
            base,
            0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80 // R, RW, RC, ER, ERW, ERC
        );
    let writable = matches!(base, 0x04 | 0x40); // RW, ERW (write-copy excluded on purpose)
    let executable = matches!(base, 0x10 | 0x20 | 0x40 | 0x80);
    (readable && !guard, writable && !guard, executable, guard)
}

/// Enumerate committed regions of `pid` via `VirtualQueryEx`.
pub fn list_regions(pid: u32) -> Result<Vec<MemRegion>> {
    let handle = ProcHandle::open(pid)?;
    let mut regions = Vec::new();
    let mut addr: u64 = 0;

    unsafe {
        while addr < USER_SPACE_MAX {
            let mut info: MemoryBasicInformation = std::mem::zeroed();
            let got = VirtualQueryEx(
                handle.raw(),
                addr as *const c_void,
                &mut info,
                std::mem::size_of::<MemoryBasicInformation>(),
            );
            if got == 0 {
                break;
            }
            if info.state == MEM_COMMIT && info.region_size > 0 {
                let (readable, writable, executable, guard) = protect_to_flags(info.protect);
                let private = info.type_ == MEM_PRIVATE || info.type_ == 0;
                let kind = if info.type_ == MEM_IMAGE {
                    "image"
                } else if info.type_ == MEM_MAPPED {
                    "mapped"
                } else {
                    "private"
                };
                let mut label = String::new();
                if readable || executable {
                    let mut buf = [0u16; 512];
                    let n = GetMappedFileNameW(
                        handle.raw(),
                        info.base_address as *const c_void,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                    );
                    if n > 0 {
                        label = String::from_utf16_lossy(&buf[..n as usize]);
                    }
                }
                let mut region = MemRegion {
                    base: info.base_address as u64,
                    size: info.region_size as u64,
                    readable,
                    writable,
                    executable,
                    private,
                    kind: kind.to_string(),
                    label,
                };
                if guard {
                    region.kind = format!("{}+guard", region.kind);
                }
                regions.push(region);
            }
            let next = (info.base_address as u64).saturating_add(info.region_size as u64);
            if next <= addr {
                break;
            }
            addr = next;
        }
    }
    Ok(regions)
}
