//! Platform abstraction layer.
//!
//! Every operating system exposes the same three capabilities to the rest of
//! the application:
//!
//! * elevation status (`is_elevated`) and relaunching with more rights,
//! * opening a process for reading (`ProcHandle`),
//! * enumerating and reading its memory regions.
//!
//! The per-OS implementations live in [`windows`], [`linux`] and [`macos`].

use anyhow::Result;

#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(windows)]
pub use windows::ProcHandle;
#[cfg(target_os = "linux")]
pub use linux::ProcHandle;
#[cfg(target_os = "macos")]
pub use macos::ProcHandle;

/// A single virtual memory region of a process.
#[derive(Debug, Clone)]
pub struct MemRegion {
    /// Start address of the region.
    pub base: u64,
    /// Size in bytes.
    pub size: u64,
    pub readable: bool,
    pub writable: bool,
    pub executable: bool,
    /// Private (anonymous) memory, not backed by a file/mapping.
    pub private: bool,
    /// Short kind label: `image`, `mapped`, `private`, `stack`, ...
    pub kind: String,
    /// Optional backing name (mapped file, exe path, `[heap]`, ...).
    pub label: String,
}

#[allow(dead_code)]
impl MemRegion {
    pub fn end(&self) -> u64 {
        self.base.saturating_add(self.size)
    }

    pub fn contains(&self, addr: u64) -> bool {
        addr >= self.base && addr < self.end()
    }

    /// POSIX-style permission string, e.g. `r-x`.
    pub fn perms(&self) -> String {
        let mut s = String::with_capacity(3);
        s.push(if self.readable { 'r' } else { '-' });
        s.push(if self.writable { 'w' } else { '-' });
        s.push(if self.executable { 'x' } else { '-' });
        s
    }

    /// Region filter used by the dumper.
    pub fn matches(&self, filter: &crate::dumper::RegionFilter) -> bool {
        match filter {
            crate::dumper::RegionFilter::All => true,
            crate::dumper::RegionFilter::Private => self.private,
            crate::dumper::RegionFilter::Executable => self.executable,
            crate::dumper::RegionFilter::Writable => self.writable && self.readable,
            crate::dumper::RegionFilter::Image => !self.private && !self.label.is_empty(),
        }
    }
}

/// True when the current process has administrator/root rights.
pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        windows::is_elevated()
    }
    #[cfg(target_os = "linux")]
    {
        linux::is_elevated()
    }
    #[cfg(target_os = "macos")]
    {
        macos::is_elevated()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        false
    }
}

/// Relaunch the current executable with elevated rights.
///
/// On Windows this triggers a UAC prompt via `ShellExecuteW("runas")`,
/// on Linux/macOS it re-runs the binary through `pkexec`/`sudo`.
/// Returns `Ok(true)` when a new elevated process was spawned.
pub fn relaunch_elevated(extra_args: &[String]) -> Result<bool> {
    let exe = std::env::current_exe()?;
    #[cfg(windows)]
    {
        windows::relaunch_elevated(&exe, extra_args)
    }
    #[cfg(target_os = "linux")]
    {
        linux::relaunch_elevated(&exe, extra_args)
    }
    #[cfg(target_os = "macos")]
    {
        macos::relaunch_elevated(&exe, extra_args)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = (exe, extra_args);
        anyhow::bail!("elevation is not supported on this platform")
    }
}

/// Enumerate readable memory regions of a process.
pub fn list_regions(pid: u32) -> Result<Vec<MemRegion>> {
    #[cfg(windows)]
    {
        windows::list_regions(pid)
    }
    #[cfg(target_os = "linux")]
    {
        linux::list_regions(pid)
    }
    #[cfg(target_os = "macos")]
    {
        macos::list_regions(pid)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        anyhow::bail!("region enumeration is not supported on this platform")
    }
}

#[allow(dead_code)]
/// Read up to `buf.len()` bytes starting at `addr` from `pid`.
/// Returns the number of bytes actually read.
pub fn read_bytes(handle: &ProcHandle, addr: u64, buf: &mut [u8]) -> Result<usize> {
    handle.read(addr, buf)
}

#[allow(dead_code)]
/// Human readable name of the current operating system.
pub fn os_pretty() -> String {
    if cfg!(windows) {
        std::env::consts::OS.to_string()
    } else if cfg!(target_os = "macos") {
        "macos".into()
    } else {
        std::env::consts::OS.to_string()
    }
}
