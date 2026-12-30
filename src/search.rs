//! Pattern search over live process memory and dump files.
//!
//! Pattern syntax:
//! * hex bytes with wildcards: `48 8B ?? 40` or `48 8B ? 40`
//! * contiguous hex: `488B??40`
//! * quoted ASCII: `"password"` (or `s"password"`)
//!
//! Wildcards (`?` / `??`) match any byte.

use crate::dumper::{DumpReader, RegionFilter};
use crate::platform::{self, ProcHandle};
use anyhow::{bail, Result};
use std::path::Path;

/// Compiled byte pattern: `None` = wildcard.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct Pattern {
    pub parts: Vec<Option<u8>>,
    pub source: String,
}

#[allow(dead_code)]
impl Pattern {
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Render back to a readable string (`48 8B ?? 40`).
    pub fn display(&self) -> String {
        self.parts
            .iter()
            .map(|b| match b {
                Some(b) => format!("{b:02X}"),
                None => "??".to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Parse a pattern from user input.
pub fn parse_pattern(input: &str) -> Result<Pattern> {
    let src = input.trim();
    if src.is_empty() {
        bail!("empty pattern");
    }

    // Quoted ASCII / s"..." -> literal bytes.
    let unquoted = if src.starts_with("s\"") && src.ends_with('"') && src.len() > 2 {
        Some(&src[2..src.len() - 1])
    } else if src.starts_with('"') && src.ends_with('"') && src.len() > 1 {
        Some(&src[1..src.len() - 1])
    } else {
        None
    };
    if let Some(text) = unquoted {
        if text.is_empty() {
            bail!("empty string pattern");
        }
        return Ok(Pattern {
            parts: text.bytes().map(Some).collect(),
            source: src.to_string(),
        });
    }

    let mut parts = Vec::new();
    for token in src.split_whitespace() {
        let t = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token);
        let lower = t.to_ascii_lowercase();
        if lower == "?" || lower == "??" || lower == "**" {
            parts.push(None);
            continue;
        }
        // Clean separators: `48,8B`, `48 8B` (already split), `\x48`.
        let cleaned: String = t
            .chars()
            .filter(|c| !matches!(c, '\\' | ',' | '|' | '-'))
            .collect();
        if cleaned.is_empty() {
            bail!("bad pattern token '{token}'");
        }
        // Contiguous form: `488B??40` - pairs of hex digits or `??`.
        if cleaned.len().is_multiple_of(2)
            && cleaned.chars().all(|c| c.is_ascii_hexdigit() || c == '?')
        {
            for pair in cleaned.as_bytes().chunks(2) {
                let s = std::str::from_utf8(pair).unwrap();
                if s.contains('?') {
                    if s == "??" {
                        parts.push(None);
                        continue;
                    }
                    bail!("bad pattern token '{token}' (half-wildcard pair '{s}' - use ??)");
                }
                parts.push(Some(u8::from_str_radix(s, 16)?));
            }
            continue;
        }
        if cleaned.len() == 1 && cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
            parts.push(Some(u8::from_str_radix(&cleaned, 16)?));
            continue;
        }
        bail!("bad pattern token '{token}' (expected hex byte, ? or quoted text)");
    }
    if parts.is_empty() {
        bail!("empty pattern");
    }
    if parts.len() > 4096 {
        bail!("pattern too long ({} bytes)", parts.len());
    }
    Ok(Pattern {
        parts,
        source: src.to_string(),
    })
}

/// One search hit.
#[derive(Debug, Clone)]
pub struct Hit {
    /// Virtual address (live process) or address inside the dump.
    pub address: u64,
    /// Actual bytes found (wildcards resolved).
    pub bytes: Vec<u8>,
}

/// Core chunked scanner.
///
/// Feeds chunks in address order; keeps an overlap window of `pat_len - 1`
/// bytes so matches spanning chunk boundaries are found exactly once.
struct Scanner {
    pat: Vec<Option<u8>>,
    tail: Vec<u8>,
    tail_addr: u64,
    hits: Vec<Hit>,
    max: usize,
}

impl Scanner {
    fn new(pat: &Pattern, max: usize) -> Self {
        Self {
            pat: pat.parts.clone(),
            tail: Vec::new(),
            tail_addr: 0,
            hits: Vec::new(),
            max,
        }
    }

    fn feed(&mut self, addr: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let keep = self.pat.len().saturating_sub(1);
        let base = if self.tail.is_empty() {
            addr
        } else {
            self.tail_addr
        };

        let mut combined: Vec<u8> = Vec::with_capacity(self.tail.len() + data.len());
        combined.extend_from_slice(&self.tail);
        combined.extend_from_slice(data);
        let old_len = self.tail.len();

        if self.hits.len() < self.max {
            let n = self.pat.len();
            if combined.len() >= n {
                for i in 0..=combined.len() - n {
                    // Matches fully inside the tail were already reported.
                    if i + n <= old_len {
                        continue;
                    }
                    let mut ok = true;
                    for (j, want) in self.pat.iter().enumerate() {
                        if let Some(w) = want {
                            if combined[i + j] != *w {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok && self.hits.len() < self.max {
                        self.hits.push(Hit {
                            address: base + i as u64,
                            bytes: combined[i..i + n].to_vec(),
                        });
                    }
                }
            }
        }

        // Update the overlap window.
        if keep == 0 {
            self.tail.clear();
            self.tail_addr = addr + data.len() as u64;
        } else if combined.len() <= keep {
            self.tail = combined;
            self.tail_addr = base;
        } else {
            let start = combined.len() - keep;
            self.tail = combined[start..].to_vec();
            self.tail_addr = base + start as u64;
        }
    }

    fn finish(mut self) -> Vec<Hit> {
        self.hits.dedup_by(|a, b| a.address == b.address);
        self.hits
    }
}

/// Progress callback: (bytes_done, bytes_total).
pub type ProgressFn<'a> = &'a mut dyn FnMut(u64, u64);

/// Scan readable regions of a live process.
pub fn scan_process(
    pid: u32,
    pattern: &Pattern,
    filter: Option<RegionFilter>,
    max_hits: usize,
    progress: ProgressFn<'_>,
) -> Result<Vec<Hit>> {
    let regions = platform::list_regions(pid)?;
    let selected: Vec<_> = regions
        .iter()
        .filter(|r| {
            r.readable
                && r.size > 0
                && filter.map(|f| r.matches(&f)).unwrap_or(true)
        })
        .collect();
    let total: u64 = selected.iter().map(|r| r.size).sum();
    let handle = ProcHandle::open(pid)?;
    let mut scanner = Scanner::new(pattern, max_hits);
    let mut done: u64 = 0;
    let chunk = 1024 * 1024;
    let mut buf = vec![0u8; chunk];

    for region in &selected {
        let mut addr = region.base;
        let mut remaining = region.size;
        while remaining > 0 {
            let want = remaining.min(chunk as u64) as usize;
            match handle.read(addr, &mut buf[..want]) {
                Ok(0) | Err(_) => {
                    // Skip unreadable span, keep scanner continuity clean.
                    addr += want as u64;
                    remaining -= want as u64;
                    done += want as u64;
                    progress(done, total);
                    continue;
                }
                Ok(n) => {
                    scanner.feed(addr, &buf[..n]);
                    addr += n as u64;
                    remaining -= n as u64;
                    done += n as u64;
                }
            }
            progress(done, total);
        }
    }
    Ok(scanner.finish())
}

/// Scan the contents of an MFDP dump; addresses are virtual addresses.
pub fn scan_dump(
    path: &Path,
    pattern: &Pattern,
    max_hits: usize,
    progress: ProgressFn<'_>,
) -> Result<Vec<Hit>> {
    let mut reader = DumpReader::open(path)?;
    let total = reader.total_size();
    let mut scanner = Scanner::new(pattern, max_hits);
    let mut done: u64 = 0;
    let chunk = 1024 * 1024;

    for idx in 0..reader.meta.regions.len() {
        let region = reader.meta.regions[idx].clone();
        let mut offset = 0u64;
        while offset < region.size {
            let want = ((region.size - offset) as usize).min(chunk);
            let data = reader.read_slice(idx, offset, want)?;
            scanner.feed(region.vaddr + offset, &data);
            offset += want as u64;
            done += want as u64;
            progress(done, total);
        }
    }
    Ok(scanner.finish())
}

/// Scan a raw binary file (offsets are file offsets).
pub fn scan_raw_file(
    path: &Path,
    pattern: &Pattern,
    max_hits: usize,
    progress: ProgressFn<'_>,
) -> Result<Vec<Hit>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let total = file.metadata()?.len();
    let mut scanner = Scanner::new(pattern, max_hits);
    let mut buf = vec![0u8; 1024 * 1024];
    let mut addr: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        scanner.feed(addr, &buf[..n]);
        addr += n as u64;
        progress(addr, total);
    }
    Ok(scanner.finish())
}

/// Format a hit as hex + ASCII preview.
pub fn hit_preview(hit: &Hit) -> (String, String) {
    let hex: String = hit
        .bytes
        .iter()
        .take(24)
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    let ascii: String = hit
        .bytes
        .iter()
        .take(24)
        .map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' })
        .collect();
    (hex, ascii)
}
