//! Dump analysis: entropy, byte histogram, embedded strings, per-region
//! statistics, and export to JSON / CSV / Markdown.

use crate::dumper::DumpReader;
use crate::integrity::hex;
use anyhow::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;

/// Shannon entropy (bits/byte) of a byte histogram.
pub fn entropy(hist: &[u64; 256], total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let mut e = 0.0f64;
    for &c in hist.iter() {
        if c == 0 {
            continue;
        }
        let p = c as f64 / total as f64;
        e -= p * p.log2();
    }
    e
}

#[derive(Debug, Clone, Serialize)]
pub struct StringHit {
    pub offset: u64,
    pub len: usize,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegionStat {
    pub index: usize,
    pub vaddr: u64,
    pub size: u64,
    pub perms: String,
    pub entropy: f64,
    pub zero_ratio: f64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DumpAnalysis {
    pub path: String,
    pub pid: u32,
    pub name: String,
    pub timestamp: u64,
    pub region_count: usize,
    pub total_bytes: u64,
    pub entropy: f64,
    pub footer_ok: bool,
    pub sha256: String,
    /// Top byte values: (byte, count).
    pub top_bytes: Vec<(u8, u64)>,
    pub strings: Vec<StringHit>,
    pub regions: Vec<RegionStat>,
    pub histogram: Vec<u64>,
}

const MAX_STRINGS: usize = 60;
const MAX_REGIONS: usize = 500;
const CHUNK: usize = 1024 * 1024;

/// Analyse a dump file. Streams region data, so memory stays bounded.
pub fn analyze(path: &Path) -> Result<DumpAnalysis> {
    let mut reader = DumpReader::open(path)?;
    let footer_ok = reader.verify()?;

    // Hash the raw file bytes for the report (separate handle, streaming).
    let mut sha = Sha256::new();
    {
        use std::io::{Read, Seek, SeekFrom};
        let mut raw = std::fs::File::open(path)?;
        raw.seek(SeekFrom::Start(0))?;
        let mut buf = vec![0u8; CHUNK];
        let len = raw.metadata()?.len();
        let mut left = len;
        while left > 0 {
            let want = (left as usize).min(buf.len());
            raw.read_exact(&mut buf[..want])?;
            sha.update(&buf[..want]);
            left -= want as u64;
        }
    }

    let mut histogram = [0u64; 256];
    let mut strings: Vec<StringHit> = Vec::new();
    let mut regions = Vec::new();
    let mut region_count = 0usize;
    let mut total_bytes = 0u64;

    for idx in 0..reader.meta.regions.len() {
        let entry = reader.meta.regions[idx].clone();
        let mut hist = [0u64; 256];
        let mut zeros = 0u64;
        let mut offset = 0u64;
        let mut run_start: Option<u64> = None;
        let mut run: Vec<u8> = Vec::new();
        let mut region_hash = Sha256::new();

        while offset < entry.size {
            let want = ((entry.size - offset) as usize).min(CHUNK);
            let data = reader.read_slice(idx, offset, want)?;
            region_hash.update(&data);
            for (i, &b) in data.iter().enumerate() {
                let abs = offset + i as u64;
                histogram[b as usize] += 1;
                hist[b as usize] += 1;
                if b == 0 {
                    zeros += 1;
                }
                if is_string_byte(b) {
                    if run.is_empty() {
                        run_start = Some(abs);
                    }
                    run.push(b);
                } else {
                    if run.len() >= 8 {
                        push_string(&mut strings, run_start.unwrap_or(abs), &run);
                    }
                    run.clear();
                    run_start = None;
                }
            }
            offset += want as u64;
        }
        if run.len() >= 8 {
            push_string(&mut strings, run_start.unwrap_or(0), &run);
        }

        let e = entropy(&hist, entry.size);
        let zero_ratio = if entry.size > 0 {
            zeros as f64 / entry.size as f64
        } else {
            0.0
        };
        regions.push(RegionStat {
            index: idx,
            vaddr: entry.vaddr,
            size: entry.size,
            perms: entry.perms(),
            entropy: e,
            zero_ratio,
            sha256: hex(&region_hash.finalize()),
        });
        region_count += 1;
        total_bytes += entry.size;
    }

    strings.sort_by_key(|s| std::cmp::Reverse(s.len));
    strings.truncate(MAX_STRINGS);
    regions.sort_by_key(|r| std::cmp::Reverse(r.size));
    regions.truncate(MAX_REGIONS);

    let mut top_bytes: Vec<(u8, u64)> = histogram
        .iter()
        .enumerate()
        .map(|(b, &c)| (b as u8, c))
        .collect();
    top_bytes.sort_by_key(|&(_, c)| std::cmp::Reverse(c));
    top_bytes.truncate(8);

    Ok(DumpAnalysis {
        path: path.display().to_string(),
        pid: reader.meta.pid,
        name: reader.meta.name.clone(),
        timestamp: reader.meta.timestamp,
        region_count,
        total_bytes,
        entropy: entropy(&histogram, total_bytes),
        footer_ok,
        sha256: hex(&sha.finalize()),
        top_bytes,
        strings,
        regions,
        histogram: histogram.to_vec(),
    })
}

fn is_string_byte(b: u8) -> bool {
    b == b'\t' || (0x20..0x7f).contains(&b)
}

fn push_string(out: &mut Vec<StringHit>, offset: u64, run: &[u8]) {
    let text: String = run.iter().map(|&b| b as char).collect();
    // Skip runs of identical characters (padding noise).
    let first = run[0];
    if run.iter().all(|&b| b == first) {
        return;
    }
    if out.len() >= MAX_STRINGS * 4 {
        return;
    }
    out.push(StringHit {
        offset,
        len: run.len(),
        text: text.chars().take(160).collect(),
    });
}

// --- export ---------------------------------------------------------------

/// Write the analysis as `json`, `csv` or `md`.
pub fn export(analysis: &DumpAnalysis, path: &Path, format: &str) -> Result<()> {
    let mut f = std::fs::File::create(path)?;
    match format {
        "json" => {
            #[derive(Serialize)]
            struct H<'a> {
                file: &'a str,
                pid: u32,
                name: &'a str,
                timestamp: u64,
                region_count: usize,
                total_bytes: u64,
                entropy: f64,
                footer_ok: bool,
                sha256: &'a str,
                top_bytes: &'a [(u8, u64)],
                strings: &'a [StringHit],
                regions: &'a [RegionStat],
            }
            let doc = H {
                file: &analysis.path,
                pid: analysis.pid,
                name: &analysis.name,
                timestamp: analysis.timestamp,
                region_count: analysis.region_count,
                total_bytes: analysis.total_bytes,
                entropy: analysis.entropy,
                footer_ok: analysis.footer_ok,
                sha256: &analysis.sha256,
                top_bytes: &analysis.top_bytes,
                strings: &analysis.strings,
                regions: &analysis.regions,
            };
            serde_json::to_writer_pretty(&f, &doc)?;
        }
        "csv" => {
            writeln!(f, "index,vaddr,size,perms,entropy,zero_ratio,sha256")?;
            for r in &analysis.regions {
                writeln!(
                    f,
                    "{},{:#x},{},{},{:.4},{:.4},{}",
                    r.index, r.vaddr, r.size, r.perms, r.entropy, r.zero_ratio, r.sha256
                )?;
            }
        }
        _ => {
            writeln!(f, "# MemForge dump analysis")?;
            writeln!(f)?;
            writeln!(f, "- file: `{}`", analysis.path)?;
            writeln!(f, "- process: {} (pid {})", analysis.name, analysis.pid)?;
            writeln!(f, "- regions: {}", analysis.region_count)?;
            writeln!(f, "- size: {} bytes", analysis.total_bytes)?;
            writeln!(f, "- entropy: {:.3} bits/byte", analysis.entropy)?;
            writeln!(f, "- footer verified: {}", analysis.footer_ok)?;
            writeln!(f, "- sha256: `{}`", analysis.sha256)?;
            writeln!(f)?;
            writeln!(f, "## Top regions")?;
            writeln!(f)?;
            writeln!(f, "| # | address | size | perms | entropy |")?;
            writeln!(f, "|---|---------|------|-------|---------|")?;
            for r in analysis.regions.iter().take(30) {
                writeln!(
                    f,
                    "| {} | `{:#x}` | {} | {} | {:.2} |",
                    r.index,
                    r.vaddr,
                    crate::system::fmt_bytes(r.size),
                    r.perms,
                    r.entropy
                )?;
            }
            writeln!(f)?;
            writeln!(f, "## Strings")?;
            writeln!(f)?;
            for s in analysis.strings.iter().take(30) {
                writeln!(f, "- `{:#x}` ({}) {}", s.offset, s.len, s.text)?;
            }
        }
    }
    f.flush()?;
    Ok(())
}

/// Count distinct byte values present.
pub fn used_byte_values(analysis: &DumpAnalysis) -> usize {
    analysis.histogram.iter().filter(|&&c| c > 0).count()
}
