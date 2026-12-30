//! The memory dumper: streams readable regions of a process into a
//! self-describing `.mfdp` container with a SHA-256 footer.
//!
//! # File format (MFDP v1, little-endian)
//!
//! ```text
//! magic        4 bytes   "MFDP"
//! version      u32       1
//! pid          u32
//! timestamp    u64       unix seconds
//! name_len     u16
//! name         name_len bytes (UTF-8)
//! region_count u32
//! regions      region_count x { vaddr u64, size u64, protect u32, flags u32 }
//! data         concatenated region contents, in table order
//! sha256       32 bytes  digest of every preceding byte
//! ```
//!
//! The format keeps virtual addresses, so dumps can be compared against each
//! other and analysed later without the original process.

use crate::integrity::hex;
use crate::platform::{self, MemRegion, ProcHandle};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const MAGIC: &[u8; 4] = b"MFDP";
pub const VERSION: u32 = 1;

// Region flags stored in the header.
pub const FLAG_READ: u32 = 1;
pub const FLAG_WRITE: u32 = 2;
pub const FLAG_EXEC: u32 = 4;
pub const FLAG_PRIVATE: u32 = 8;

/// Which regions to include in a dump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionFilter {
    All,
    Private,
    Executable,
    Writable,
    Image,
}

impl RegionFilter {
    pub const ALL: [RegionFilter; 5] = [
        RegionFilter::All,
        RegionFilter::Private,
        RegionFilter::Executable,
        RegionFilter::Writable,
        RegionFilter::Image,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RegionFilter::All => "all",
            RegionFilter::Private => "private",
            RegionFilter::Executable => "exec",
            RegionFilter::Writable => "rw",
            RegionFilter::Image => "image",
        }
    }

    pub fn cycle(self) -> RegionFilter {
        let idx = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn from_label(s: &str) -> Option<RegionFilter> {
        Self::ALL
            .iter()
            .copied()
            .find(|f| f.label() == s.to_ascii_lowercase())
    }
}

/// One region entry as stored in the dump header.
#[derive(Debug, Clone)]
#[allow(dead_code)] // complete header representation
pub struct RegionEntry {
    pub vaddr: u64,
    pub size: u64,
    pub protect: u32,
    pub flags: u32,
}

#[allow(dead_code)]
impl RegionEntry {
    pub fn readable(&self) -> bool {
        self.flags & FLAG_READ != 0
    }
    pub fn writable(&self) -> bool {
        self.flags & FLAG_WRITE != 0
    }
    pub fn executable(&self) -> bool {
        self.flags & FLAG_EXEC != 0
    }
    pub fn private(&self) -> bool {
        self.flags & FLAG_PRIVATE != 0
    }
    /// `r-x` style string.
    pub fn perms(&self) -> String {
        let mut s = String::with_capacity(3);
        s.push(if self.readable() { 'r' } else { '-' });
        s.push(if self.writable() { 'w' } else { '-' });
        s.push(if self.executable() { 'x' } else { '-' });
        s
    }
}

/// Progress snapshot reported while dumping.
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct DumpProgress {
    pub done: u64,
    pub total: u64,
    pub regions_done: usize,
    pub regions_total: usize,
    pub current_addr: u64,
}

/// Result of a completed dump.
#[derive(Debug, Clone)]
pub struct DumpStats {
    pub path: PathBuf,
    pub bytes: u64,
    pub regions: usize,
    pub skipped: u64,
    pub elapsed_ms: u128,
    pub sha256: String,
}

/// Options for [`dump`].
pub struct DumpOptions {
    pub pid: u32,
    pub name: String,
    pub filter: RegionFilter,
    pub out: PathBuf,
    pub chunk: usize,
    /// Optional cap: stop adding regions once this many bytes are included
    /// (at least one region is always taken). Used by the self-test.
    pub max_total: Option<u64>,
}

fn region_flags(r: &MemRegion) -> u32 {
    let mut f = 0;
    if r.readable {
        f |= FLAG_READ;
    }
    if r.writable {
        f |= FLAG_WRITE;
    }
    if r.executable {
        f |= FLAG_EXEC;
    }
    if r.private {
        f |= FLAG_PRIVATE;
    }
    f
}

fn write_all_hashed(file: &mut File, hasher: &mut Sha256, data: &[u8]) -> Result<()> {
    file.write_all(data)?;
    hasher.update(data);
    Ok(())
}

/// Dump matching regions of `pid` into `opts.out`.
///
/// Read failures on individual pages are zero-filled and counted as
/// `skipped`, so a dump of a process with guarded/uncommitted pages still
/// completes and keeps a consistent layout.
pub fn dump(opts: &DumpOptions, mut progress: impl FnMut(&DumpProgress)) -> Result<DumpStats> {
    let started = Instant::now();
    let all = platform::list_regions(opts.pid)?;
    let mut regions: Vec<&MemRegion> = all
        .iter()
        .filter(|r| r.readable && r.size > 0 && r.matches(&opts.filter))
        .collect();
    if let Some(cap) = opts.max_total {
        let mut acc = 0u64;
        let mut kept = Vec::new();
        for r in regions {
            if acc >= cap && !kept.is_empty() {
                break;
            }
            acc = acc.saturating_add(r.size);
            kept.push(r);
        }
        regions = kept;
    }
    if regions.is_empty() {
        bail!(
            "no readable regions match filter '{}' (pid {})",
            opts.filter.label(),
            opts.pid
        );
    }

    let total: u64 = regions.iter().map(|r| r.size).sum();
    let handle = ProcHandle::open(opts.pid)?;

    if let Some(parent) = opts.out.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let mut file = File::create(&opts.out)
        .with_context(|| format!("cannot create {}", opts.out.display()))?;
    let mut hasher = Sha256::new();

    // --- header ------------------------------------------------------------
    let name_bytes = opts.name.as_bytes();
    if name_bytes.len() > u16::MAX as usize {
        bail!("process name too long");
    }
    let mut header = Vec::with_capacity(64 + name_bytes.len());
    header.extend_from_slice(MAGIC);
    header.extend_from_slice(&VERSION.to_le_bytes());
    header.extend_from_slice(&opts.pid.to_le_bytes());
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    header.extend_from_slice(&ts.to_le_bytes());
    header.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    header.extend_from_slice(name_bytes);
    header.extend_from_slice(&(regions.len() as u32).to_le_bytes());
    write_all_hashed(&mut file, &mut hasher, &header)?;

    // --- region table ------------------------------------------------------
    for r in &regions {
        let mut entry = Vec::with_capacity(24);
        entry.extend_from_slice(&r.base.to_le_bytes());
        entry.extend_from_slice(&r.size.to_le_bytes());
        entry.extend_from_slice(&r.protect_for_dump().to_le_bytes());
        entry.extend_from_slice(&region_flags(r).to_le_bytes());
        write_all_hashed(&mut file, &mut hasher, &entry)?;
    }

    // --- data --------------------------------------------------------------
    let chunk = opts.chunk.clamp(64 * 1024, 64 * 1024 * 1024);
    let mut buf = vec![0u8; chunk];
    let mut done: u64 = 0;
    let mut skipped: u64 = 0;
    let mut report = DumpProgress {
        total,
        regions_total: regions.len(),
        ..Default::default()
    };
    progress(&report);

    for (idx, region) in regions.iter().enumerate() {
        let mut addr = region.base;
        let mut remaining = region.size;
        while remaining > 0 {
            let want = remaining.min(chunk as u64) as usize;
            let read = handle.read(addr, &mut buf[..want]).unwrap_or(0);
            if read < want {
                // Unreadable tail: zero-fill to keep the layout consistent.
                buf[read..want].fill(0);
                skipped += (want - read) as u64;
            }
            file.write_all(&buf[..want])?;
            hasher.update(&buf[..want]);
            addr += want as u64;
            remaining -= want as u64;
            done += want as u64;
            report.done = done;
            report.current_addr = addr;
            progress(&report);
        }
        report.regions_done = idx + 1;
    }

    // --- footer ------------------------------------------------------------
    let digest = hasher.finalize();
    file.write_all(&digest)?;
    file.flush()?;
    drop(file);

    Ok(DumpStats {
        path: opts.out.clone(),
        bytes: total,
        regions: regions.len(),
        skipped,
        elapsed_ms: started.elapsed().as_millis(),
        sha256: hex(&digest),
    })
}

/// Helper so `MemRegion` can expose its raw protection mask on Windows.
trait ProtectForDump {
    fn protect_for_dump(&self) -> u32;
}

impl ProtectForDump for MemRegion {
    fn protect_for_dump(&self) -> u32 {
        // Encode permissions compactly: bits 0..2 as r/w/x, rest reserved.
        let mut p = 0u32;
        if self.readable {
            p |= 1;
        }
        if self.writable {
            p |= 2;
        }
        if self.executable {
            p |= 4;
        }
        p
    }
}

// --- reading dumps back ---------------------------------------------------

/// Opened `.mfdp` dump.
#[allow(dead_code)]
pub struct DumpReader {
    file: File,
    pub path: PathBuf,
    pub meta: DumpMeta,
    data_start: u64,
    footer: [u8; 32],
}

#[derive(Debug, Clone)]
pub struct DumpMeta {
    pub pid: u32,
    pub name: String,
    pub timestamp: u64,
    pub regions: Vec<RegionEntry>,
}

impl DumpReader {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file =
            File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let mut magic = [0u8; 4];
        file.read_exact(&mut magic).context("truncated dump")?;
        if &magic != MAGIC {
            bail!("{} is not an MFDP dump (bad magic)", path.display());
        }
        let version = read_u32(&mut file)?;
        if version != VERSION {
            bail!("unsupported MFDP version {version}");
        }
        let pid = read_u32(&mut file)?;
        let timestamp = read_u64(&mut file)?;
        let name_len = read_u16(&mut file)? as usize;
        let mut name_buf = vec![0u8; name_len];
        file.read_exact(&mut name_buf).context("truncated dump")?;
        let name = String::from_utf8_lossy(&name_buf).into_owned();
        let region_count = read_u32(&mut file)? as usize;
        if region_count > 10_000_000 {
            bail!("corrupt dump: {region_count} regions");
        }
        let mut regions = Vec::with_capacity(region_count.min(1 << 20));
        for _ in 0..region_count {
            let vaddr = read_u64(&mut file)?;
            let size = read_u64(&mut file)?;
            let protect = read_u32(&mut file)?;
            let flags = read_u32(&mut file)?;
            regions.push(RegionEntry {
                vaddr,
                size,
                protect,
                flags,
            });
        }
        let data_start = file.stream_position()?;
        let file_len = file.metadata()?.len();
        if file_len < data_start + 32 {
            bail!("truncated dump: missing data/footer");
        }
        file.seek(SeekFrom::End(-32))?;
        let mut footer = [0u8; 32];
        file.read_exact(&mut footer)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
            meta: DumpMeta {
                pid,
                name,
                timestamp,
                regions,
            },
            data_start,
            footer,
        })
    }

    pub fn total_size(&self) -> u64 {
        self.meta.regions.iter().map(|r| r.size).sum()
    }

    /// Byte offset of region `idx` inside the data section.
    fn region_offset(&self, idx: usize) -> u64 {
        self.meta.regions[..idx].iter().map(|r| r.size).sum()
    }

    /// Read a slice of a region: `offset` within the region, up to `len` bytes.
    pub fn read_slice(&mut self, idx: usize, offset: u64, len: usize) -> Result<Vec<u8>> {
        let region = &self.meta.regions[idx];
        let offset = offset.min(region.size);
        let len = (len as u64).min(region.size - offset) as usize;
        let pos = self.data_start + self.region_offset(idx) + offset;
        self.file.seek(SeekFrom::Start(pos))?;
        let mut buf = vec![0u8; len];
        self.file.read_exact(&mut buf)?;
        Ok(buf)
    }

    /// Read a whole region (careful with huge regions - prefer `read_slice`).
    #[allow(dead_code)]
    pub fn read_region(&mut self, idx: usize) -> Result<Vec<u8>> {
        let size = self.meta.regions[idx].size;
        if size > 512 * 1024 * 1024 {
            bail!("region {idx} is {} bytes; use streaming", size);
        }
        self.read_slice(idx, 0, size as usize)
    }

    /// Recompute and compare the SHA-256 footer.
    pub fn verify(&mut self) -> Result<bool> {
        let file_len = self.file.metadata()?.len();
        let hashed_len = file_len.saturating_sub(32);
        self.file.seek(SeekFrom::Start(0))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1024 * 1024];
        let mut pos = 0u64;
        while pos < hashed_len {
            let want = ((hashed_len - pos) as usize).min(buf.len());
            self.file.read_exact(&mut buf[..want])?;
            hasher.update(&buf[..want]);
            pos += want as u64;
        }
        let digest_hex = hex(&hasher.finalize());
        Ok(digest_hex == hex(&self.footer))
    }
}

fn read_u16(f: &mut File) -> Result<u16> {
    let mut b = [0u8; 2];
    f.read_exact(&mut b)?;
    Ok(u16::from_le_bytes(b))
}
fn read_u32(f: &mut File) -> Result<u32> {
    let mut b = [0u8; 4];
    f.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn read_u64(f: &mut File) -> Result<u64> {
    let mut b = [0u8; 8];
    f.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

/// List `.mfdp` files in a directory, newest first.
pub fn list_dumps(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("mfdp") {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                out.push((p, size));
            }
        }
    }
    out.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
    out
}
