//! macOS implementation: Mach APIs (`task_for_pid`, `mach_vm_read`,
//! `mach_vm_region`).
//!
//! These calls are stable XNU ABIs. Note that reading another process on
//! macOS requires root (or the `get-task-allow` entitlement for processes you
//! own); MemForge reports a clear error when the task port cannot be taken.

#![cfg(target_os = "macos")]

use super::MemRegion;
use anyhow::{bail, Result};
use std::ffi::c_void;

type KernReturn = i32;
type MachPort = u32;
type MfCount = u32;

const KERN_SUCCESS: KernReturn = 0;
const VM_REGION_BASIC_INFO_64: u32 = 9;

#[repr(C)]
#[derive(Default)]
struct VmRegionBasicInfo64 {
    protection: i32,
    max_protection: i32,
    inherit: u32,
    shared: u32,
    reserved: u32,
    _pad: u32, // align `offset` to 8 bytes, matching the XNU header
    offset: u64,
    behavior: i32,
    user_tag: u16,
    pages_resident: u16,
    pages_swapped: u16,
    pages_shared_now_private: u16,
    pages_dirtied: u16,
    ref_count: u16,
    shadow_depth: u16,
    external_pager: u16,
    share_mode: u16,
}

extern "C" {
    fn mach_task_self() -> MachPort;
    fn task_for_pid(target_tport: MachPort, pid: i32, t: *mut MachPort) -> KernReturn;
    fn mach_vm_read(
        task: MachPort,
        address: u64,
        size: u64,
        data: *mut *mut u8,
        out_size: *mut u64,
    ) -> KernReturn;
    fn mach_vm_region(
        task: MachPort,
        address: *mut u64,
        size: *mut u64,
        flavor: u32,
        info: *mut c_void,
        count: *mut MfCount,
    ) -> KernReturn;
    fn vm_deallocate(task: MachPort, address: u64, size: u64) -> KernReturn;
    fn geteuid() -> u32;
}

/// Read handle wrapping a Mach task port.
pub struct ProcHandle {
    pub pid: u32,
    task: MachPort,
}

unsafe impl Send for ProcHandle {}

impl ProcHandle {
    pub fn open(pid: u32) -> Result<Self> {
        let mut task: MachPort = 0;
        let kr = unsafe { task_for_pid(mach_task_self(), pid as i32, &mut task) };
        if kr != KERN_SUCCESS {
            bail!(
                "task_for_pid({pid}) returned {kr} - run MemForge as root (sudo memforge ...)"
            );
        }
        Ok(Self { pid, task })
    }

    /// Read up to `buf.len()` bytes at `addr`; returns bytes read.
    pub fn read(&self, addr: u64, buf: &mut [u8]) -> Result<usize> {
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut out: u64 = 0;
        let kr = unsafe {
            mach_vm_read(
                self.task,
                addr,
                buf.len() as u64,
                &mut data,
                &mut out,
            )
        };
        if kr != KERN_SUCCESS || data.is_null() {
            bail!("mach_vm_read(0x{addr:x}) failed: {kr}");
        }
        let n = (out as usize).min(buf.len());
        unsafe {
            std::ptr::copy_nonoverlapping(data, buf.as_mut_ptr(), n);
            vm_deallocate(self.task, data as u64, out);
        }
        Ok(n)
    }
}

impl Drop for ProcHandle {
    fn drop(&mut self) {
        // mach ports are released by the kernel when the task port reference
        // count drops; nothing to do here beyond keeping the field alive.
    }
}

/// Root check.
pub fn is_elevated() -> bool {
    unsafe { geteuid() == 0 }
}

/// Re-run through `sudo`.
pub fn relaunch_elevated(exe: &std::path::Path, extra_args: &[String]) -> Result<bool> {
    let mut cmd = std::process::Command::new("sudo");
    cmd.arg("-E").arg(exe).args(extra_args);
    match cmd.spawn() {
        Ok(_) => Ok(true),
        Err(e) => bail!("cannot relaunch elevated: {e}"),
    }
}

/// Enumerate committed regions through `mach_vm_region`.
pub fn list_regions(pid: u32) -> Result<Vec<MemRegion>> {
    let handle = ProcHandle::open(pid)?;
    let mut regions = Vec::new();
    let mut addr: u64 = 0;

    // Walk the whole 64-bit user address space.
    while addr < 0x0000_7FFF_FFFF_FFFF {
        let mut size: u64 = 0;
        let mut info = VmRegionBasicInfo64::default();
        let mut count: MfCount =
            (std::mem::size_of::<VmRegionBasicInfo64>() / std::mem::size_of::<u32>()) as MfCount;
        let kr = unsafe {
            mach_vm_region(
                handle.task,
                &mut addr,
                &mut size,
                VM_REGION_BASIC_INFO_64,
                &mut info as *mut _ as *mut c_void,
                &mut count,
            )
        };
        if kr != KERN_SUCCESS {
            if regions.is_empty() {
                anyhow::bail!("mach_vm_region failed: {kr} - insufficient rights");
            }
            break;
        }
        if size == 0 {
            break;
        }
        let prot = info.protection;
        regions.push(MemRegion {
            base: addr,
            size,
            readable: prot & 0x01 != 0,           // VM_PROT_READ
            writable: prot & 0x02 != 0,           // VM_PROT_WRITE
            executable: prot & 0x04 != 0,         // VM_PROT_EXECUTE
            private: info.shared == 0,
            kind: if info.shared != 0 { "mapped" } else { "private" }.into(),
            label: String::new(),
        });
        addr = addr.saturating_add(size);
    }
    Ok(regions)
}
