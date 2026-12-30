//! Linux implementation: `/proc` based region enumeration and memory reads.

#![cfg(target_os = "linux")]

use super::MemRegion;
use anyhow::{bail, Context, Result};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

/// Read handle backed by `/proc/<pid>/mem`.
pub struct ProcHandle {
    pub pid: u32,
    file: File,
}

impl ProcHandle {
    pub fn open(pid: u32) -> Result<Self> {
        let path = format!("/proc/{pid}/mem");
        let file = File::open(&path)
            .with_context(|| format!("cannot open {path} (need root or ptrace rights)"))?;
        Ok(Self { pid, file })
    }

    /// Read up to `buf.len()` bytes at `addr`; returns bytes read.
    pub fn read(&self, addr: u64, buf: &mut [u8]) -> Result<usize> {
        match self.file.read_at(buf, addr) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(0),
            Err(e) => {
                // Short reads across unmapped gaps are normal: retry byte-wise
                // to find out how much is actually contiguous.
                if e.kind() == std::io::ErrorKind::InvalidInput {
                    let mut n = 0;
                    while n < buf.len() {
                        match self.file.read_at(&mut buf[n..n + 1], addr + n as u64) {
                            Ok(0) => break,
                            Ok(_) => n += 1,
                            Err(_) => break,
                        }
                    }
                    if n > 0 {
                        return Ok(n);
                    }
                }
                bail!("read at 0x{addr:x} failed: {e}")
            }
        }
    }
}

/// `geteuid() == 0` - true for root.
pub fn is_elevated() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(1).map(|s| s == "0"))
        })
        .unwrap_or(false)
}

/// Re-run the binary through `pkexec` (preferred) or `sudo`.
pub fn relaunch_elevated(exe: &Path, extra_args: &[String]) -> Result<bool> {
    let candidates: [(&str, Vec<&str>); 2] = [
        ("pkexec", vec![]),
        ("sudo", vec!["-E"]),
    ];
    for (prog, prefix) in candidates {
        let mut cmd = std::process::Command::new(prog);
        cmd.args(&prefix).arg(exe).args(extra_args);
        match cmd.spawn() {
            Ok(_) => return Ok(true),
            Err(_) => continue,
        }
    }
    bail!("neither pkexec nor sudo is available")
}

fn hex_range(range: &str) -> Option<(u64, u64)> {
    let (a, b) = range.split_once('-')?;
    Some((u64::from_str_radix(a, 16).ok()?, u64::from_str_radix(b, 16).ok()?))
}

/// Parse `/proc/<pid>/maps`.
pub fn list_regions(pid: u32) -> Result<Vec<MemRegion>> {
    let path = format!("/proc/{pid}/maps");
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("cannot read {path} (need root or ptrace rights)"))?;
    let mut regions = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let range = match it.next() {
            Some(r) => r,
            None => continue,
        };
        let perms = it.next().unwrap_or("----");
        let _offset = it.next();
        let _dev = it.next();
        let _inode = it.next();
        let label = it.collect::<Vec<_>>().join(" ");
        let (base, end) = match hex_range(range) {
            Some(v) => v,
            None => continue,
        };
        let size = end.saturating_sub(base);
        if size == 0 {
            continue;
        }
        let chars: Vec<char> = perms.chars().collect();
        let readable = chars.first() == Some(&'r');
        let writable = chars.first() == Some(&'r') && chars.get(1) == Some(&'w');
        let executable = chars.get(2) == Some(&'x');
        let private = chars.get(3) == Some(&'p');
        let kind = if label.starts_with('[') {
            label.trim_matches(|c| c == '[' || c == ']').to_string()
        } else if label.is_empty() {
            "private".to_string()
        } else if executable {
            "image".to_string()
        } else {
            "mapped".to_string()
        };
        regions.push(MemRegion {
            base,
            size,
            readable,
            writable,
            executable,
            private,
            kind,
            label,
        });
    }
    Ok(regions)
}
