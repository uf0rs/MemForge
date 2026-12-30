//! Comparison of two MFDP dumps: which regions appeared, disappeared or
//! changed between snapshots of the same (or different) process.

use crate::dumper::DumpReader;
use anyhow::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DeltaState {
    /// Region present in both and byte-identical.
    Same,
    /// Same address, different contents.
    Modified,
    /// Only in A.
    OnlyA,
    /// Only in B.
    OnlyB,
}

impl DeltaState {
    pub fn label(self) -> &'static str {
        match self {
            DeltaState::Same => "same",
            DeltaState::Modified => "modified",
            DeltaState::OnlyA => "only-a",
            DeltaState::OnlyB => "only-b",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RegionDelta {
    pub vaddr: u64,
    pub size_a: Option<u64>,
    pub size_b: Option<u64>,
    pub state: DeltaState,
    /// SHA-256 of the region contents in A / B (empty when absent).
    pub sha_a: String,
    pub sha_b: String,
    pub entropy_delta: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Comparison {
    pub a: String,
    pub b: String,
    pub pid_a: u32,
    pub pid_b: u32,
    pub bytes_a: u64,
    pub bytes_b: u64,
    pub same: usize,
    pub modified: usize,
    pub only_a: usize,
    pub only_b: usize,
    pub changed_bytes: u64,
    pub deltas: Vec<RegionDelta>,
}

fn region_digest(reader: &mut DumpReader, idx: usize) -> Result<(String, f64)> {
    let size = reader.meta.regions[idx].size;
    let mut hasher = Sha256::new();
    let mut hist = [0u64; 256];
    let mut offset = 0u64;
    while offset < size {
        let want = ((size - offset) as usize).min(1024 * 1024);
        let data = reader.read_slice(idx, offset, want)?;
        hasher.update(&data);
        for &b in &data {
            hist[b as usize] += 1;
        }
        offset += want as u64;
    }
    Ok((
        crate::integrity::hex(&hasher.finalize()),
        crate::analysis::entropy(&hist, size),
    ))
}

/// Compare two dumps region-by-region (matched by virtual address).
///
/// `progress` receives (steps_done, steps_total).
pub fn compare(
    a: &Path,
    b: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<Comparison> {
    let mut ra = DumpReader::open(a)?;
    let mut rb = DumpReader::open(b)?;

    let map_a: BTreeMap<u64, usize> = ra
        .meta
        .regions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.vaddr, i))
        .collect();
    let map_b: BTreeMap<u64, usize> = rb
        .meta
        .regions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.vaddr, i))
        .collect();

    let steps = (map_a.len() + map_b.len()) as u64;
    let mut done = 0u64;
    let mut deltas = Vec::new();
    let mut same = 0;
    let mut modified = 0;
    let mut only_a = 0;
    let mut only_b = 0;
    let mut changed_bytes = 0u64;

    // Union of addresses, ordered.
    let mut all: Vec<u64> = map_a.keys().chain(map_b.keys()).copied().collect();
    all.sort_unstable();
    all.dedup();

    for addr in all {
        let ia = map_a.get(&addr).copied();
        let ib = map_b.get(&addr).copied();
        let (state, sha_a, sha_b, size_a, size_b, ent_delta) = match (ia, ib) {
            (Some(x), Some(y)) => {
                let (ha, ea) = region_digest(&mut ra, x)?;
                done += 1;
                progress(done, steps);
                let (hb, eb) = region_digest(&mut rb, y)?;
                done += 1;
                progress(done, steps);
                let sa = ra.meta.regions[x].size;
                let sb = rb.meta.regions[y].size;
                let st = if ha == hb && sa == sb {
                    same += 1;
                    DeltaState::Same
                } else {
                    modified += 1;
                    changed_bytes += sa.max(sb);
                    DeltaState::Modified
                };
                (st, ha, hb, Some(sa), Some(sb), eb - ea)
            }
            (Some(x), None) => {
                let (ha, _) = region_digest(&mut ra, x)?;
                done += 1;
                progress(done, steps);
                only_a += 1;
                changed_bytes += ra.meta.regions[x].size;
                (
                    DeltaState::OnlyA,
                    ha,
                    String::new(),
                    Some(ra.meta.regions[x].size),
                    None,
                    0.0,
                )
            }
            (None, Some(y)) => {
                let (hb, _) = region_digest(&mut rb, y)?;
                done += 1;
                progress(done, steps);
                only_b += 1;
                changed_bytes += rb.meta.regions[y].size;
                (
                    DeltaState::OnlyB,
                    String::new(),
                    hb,
                    None,
                    Some(rb.meta.regions[y].size),
                    0.0,
                )
            }
            (None, None) => unreachable!(),
        };
        deltas.push(RegionDelta {
            vaddr: addr,
            size_a,
            size_b,
            state,
            sha_a,
            sha_b,
            entropy_delta: ent_delta,
        });
    }

    Ok(Comparison {
        a: a.display().to_string(),
        b: b.display().to_string(),
        pid_a: ra.meta.pid,
        pid_b: rb.meta.pid,
        bytes_a: ra.total_size(),
        bytes_b: rb.total_size(),
        same,
        modified,
        only_a,
        only_b,
        changed_bytes,
        deltas,
    })
}

/// Export a comparison as pretty JSON or Markdown.
pub fn export(cmp: &Comparison, path: &Path, format: &str) -> Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(path)?;
    if format == "json" {
        serde_json::to_writer_pretty(&f, cmp)?;
    } else {
        writeln!(f, "# MemForge dump comparison")?;
        writeln!(f)?;
        writeln!(f, "- A: `{}` (pid {})", cmp.a, cmp.pid_a)?;
        writeln!(f, "- B: `{}` (pid {})", cmp.b, cmp.pid_b)?;
        writeln!(f, "- identical regions: {}", cmp.same)?;
        writeln!(f, "- modified regions: {}", cmp.modified)?;
        writeln!(f, "- only in A: {}", cmp.only_a)?;
        writeln!(f, "- only in B: {}", cmp.only_b)?;
        writeln!(f, "- changed bytes: {}", crate::system::fmt_bytes(cmp.changed_bytes))?;
        writeln!(f)?;
        writeln!(f, "| address | state | size A | size B |")?;
        writeln!(f, "|---------|-------|--------|--------|")?;
        for d in cmp.deltas.iter().take(200) {
            writeln!(
                f,
                "| `{:#x}` | {} | {} | {} |",
                d.vaddr,
                d.state.label(),
                d.size_a.map(crate::system::fmt_bytes).unwrap_or_else(|| "-".into()),
                d.size_b.map(crate::system::fmt_bytes).unwrap_or_else(|| "-".into()),
            )?;
        }
    }
    f.flush()?;
    Ok(())
}
