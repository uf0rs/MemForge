//! Built-in self test: exercises i18n, platform access, the dumper, the
//! analysis/compare/search pipeline, integrity checks and the DSL - without
//! needing the TUI. Exits non-zero on any failed step.

use crate::cli::CliHost;
use crate::config::{Config, Lang};
use crate::dsl;
use crate::dumper::{self, DumpOptions, RegionFilter};
use crate::integrity;
use crate::i18n;
use crate::platform::{self, ProcHandle};
use crate::search;
use crate::system;
use anyhow::{bail, Result};

struct Counter {
    passed: usize,
    failed: usize,
}

impl Counter {
    fn step(&mut self, name: &str, f: impl FnOnce() -> std::result::Result<(), String>) {
        match f() {
            Ok(()) => {
                self.passed += 1;
                println!("  [ok] {name}");
            }
            Err(e) => {
                self.failed += 1;
                println!("  [FAIL] {name} - {e}");
            }
        }
    }
}

pub fn run(lang: Lang) -> Result<()> {
    println!("MEMFORGE smoke test");
    println!("  version: {}", env!("CARGO_PKG_VERSION"));
    println!(
        "  os     : {}/{}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("  lang   : {}", lang.code());
    println!();

    let mut c = Counter {
        passed: 0,
        failed: 0,
    };

    // 1. Localization completeness -----------------------------------------
    c.step("i18n: all keys present in en/ru/fr", || {
        let mut missing = Vec::new();
        for l in [Lang::En, Lang::Ru, Lang::Fr] {
            for k in i18n::missing_keys(l) {
                missing.push(format!("{}:{k}", l.code()));
            }
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{} keys missing: {}",
                missing.len(),
                missing.join(", ")
            ))
        }
    });
    c.step("i18n: substitution works", || {
        let s = i18n::tr(Lang::Ru, "toast.target_set", &["42", "test"]);
        if s.contains("42") && s.contains("test") {
            Ok(())
        } else {
            Err(format!("got '{s}'"))
        }
    });

    // 2. Configuration ------------------------------------------------------
    c.step("config: save/load roundtrip", || {
        let cfg = Config::load();
        cfg.save().map_err(|e| e.to_string())?;
        let cfg2 = Config::load();
        if cfg2.lang == cfg.lang && cfg2.dump_dir == cfg.dump_dir {
            Ok(())
        } else {
            Err("loaded config differs".into())
        }
    });

    // 3. Platform -----------------------------------------------------------
    let elevated = platform::is_elevated();
    println!(
        "  [i] elevation: {}",
        if elevated { "admin/root" } else { "regular user" }
    );
    c.step("platform: enumerate own memory regions", || {
        let pid = std::process::id();
        let regions = platform::list_regions(pid).map_err(|e| format!("{e:#}"))?;
        if regions.is_empty() {
            Err("no regions".into())
        } else if !regions.iter().any(|r| r.readable) {
            Err("no readable regions".into())
        } else {
            Ok(())
        }
    });
    c.step("platform: read own memory", || {
        let pid = std::process::id();
        let regions = platform::list_regions(pid).map_err(|e| format!("{e:#}"))?;
        let region = regions
            .iter()
            .find(|r| r.readable && r.size >= 16)
            .ok_or("no readable region of at least 16 bytes")?;
        let handle = ProcHandle::open(pid).map_err(|e| format!("{e:#}"))?;
        let mut buf = [0u8; 16];
        let n = handle
            .read(region.base, &mut buf)
            .map_err(|e| format!("{e:#}"))?;
        if n == 0 {
            Err("read returned 0 bytes".into())
        } else {
            Ok(())
        }
    });

    // 4. Dumper -------------------------------------------------------------
    let workdir = std::env::temp_dir().join("memforge-smoke");
    let _ = std::fs::create_dir_all(&workdir);
    let dump_path = workdir.join("self.mfdp");
    let _ = std::fs::remove_file(&dump_path);
    let mut dump_stats: Option<dumper::DumpStats> = None;

    c.step("dumper: dump own process (<=8 MiB)", || {
        let opts = DumpOptions {
            pid: std::process::id(),
            name: "memforge-self".into(),
            filter: RegionFilter::All,
            out: dump_path.clone(),
            chunk: 1024 * 1024,
            max_total: Some(8 * 1024 * 1024),
        };
        let stats = dumper::dump(&opts, |_| {}).map_err(|e| format!("{e:#}"))?;
        if stats.regions == 0 || stats.bytes == 0 {
            return Err("empty dump".into());
        }
        let on_disk = std::fs::metadata(&dump_path)
            .map_err(|e| e.to_string())?
            .len();
        if on_disk < stats.bytes {
            return Err(format!(
                "file smaller than payload ({on_disk} < {})",
                stats.bytes
            ));
        }
        dump_stats = Some(stats);
        Ok(())
    });

    // 5. Integrity ----------------------------------------------------------
    c.step("integrity: sha256 of the dump", || {
        integrity::sha256_file(&dump_path)
            .map(|_| ())
            .map_err(|e| format!("{e:#}"))
    });

    // 6. Reader + footer verification ---------------------------------------
    c.step("dumper: reopen + verify footer", || {
        let mut reader = dumper::DumpReader::open(&dump_path).map_err(|e| format!("{e:#}"))?;
        if reader.meta.regions.is_empty() {
            return Err("no regions in header".into());
        }
        let ok = reader.verify().map_err(|e| format!("{e:#}"))?;
        if ok {
            Ok(())
        } else {
            Err("footer mismatch".into())
        }
    });

    // 7. Analysis -----------------------------------------------------------
    c.step("analysis: entropy/strings/regions", || {
        let a = crate::analysis::analyze(&dump_path).map_err(|e| format!("{e:#}"))?;
        if !a.footer_ok {
            return Err("footer not verified".into());
        }
        if a.region_count == 0 || a.total_bytes == 0 {
            return Err("empty analysis".into());
        }
        if !(0.0..=8.0).contains(&a.entropy) {
            return Err(format!("entropy out of range: {}", a.entropy));
        }
        if a.strings.len() > 50_000 {
            return Err("string extraction runaway".into());
        }
        Ok(())
    });

    // 8. Export -------------------------------------------------------------
    c.step("analysis: export json/csv/md", || {
        let a = crate::analysis::analyze(&dump_path).map_err(|e| format!("{e:#}"))?;
        for fmt in ["json", "csv", "md"] {
            let out = workdir.join(format!("report.{fmt}"));
            crate::analysis::export(&a, out.as_path(), fmt).map_err(|e| format!("{e:#}"))?;
            if !out.exists() {
                return Err(format!("{fmt} export missing"));
            }
        }
        Ok(())
    });

    // 9. Compare with itself ------------------------------------------------
    c.step("compare: dump vs itself", || {
        let c2 = crate::compare::compare(&dump_path, &dump_path, |_, _| {})
            .map_err(|e| format!("{e:#}"))?;
        if c2.modified != 0 || c2.only_a != 0 || c2.only_b != 0 {
            return Err(format!(
                "expected no differences, got mod={} a={} b={}",
                c2.modified, c2.only_a, c2.only_b
            ));
        }
        if c2.same == 0 {
            return Err("no common regions".into());
        }
        Ok(())
    });

    // 10. Search ------------------------------------------------------------
    c.step("search: parser accepts good patterns", || {
        for p in [
            "48 8B ?? 40",
            "488B??40",
            "\"secret\"",
            "s\"text\"",
            "0x41 0x42",
        ] {
            search::parse_pattern(p).map_err(|e| format!("{p}: {e}"))?;
        }
        if search::parse_pattern("zz zz").is_ok() {
            return Err("bad pattern accepted".into());
        }
        if search::parse_pattern("").is_ok() {
            return Err("empty pattern accepted".into());
        }
        Ok(())
    });
    c.step("search: scan own dump", || {
        let pat = search::parse_pattern("00 00").unwrap();
        let hits = search::scan_dump(&dump_path, &pat, 100, &mut |_, _| {})
            .map_err(|e| format!("{e:#}"))?;
        if hits.is_empty() {
            return Err("no hits for 00 00 in a memory dump".into());
        }
        // Boundary correctness: every hit must lie inside some region.
        let reader = dumper::DumpReader::open(&dump_path).map_err(|e| format!("{e:#}"))?;
        for h in hits.iter().take(10) {
            let inside = reader
                .meta
                .regions
                .iter()
                .any(|r| h.address >= r.vaddr && h.address + 8 <= r.vaddr + r.size);
            if !inside {
                return Err(format!("hit {:#x} outside any region", h.address));
            }
        }
        Ok(())
    });
    c.step("search: scan live own process (exec regions)", || {
        let pat = search::parse_pattern("4D 5A").unwrap();
        let hits = search::scan_process(
            std::process::id(),
            &pat,
            Some(RegionFilter::Executable),
            100,
            &mut |_, _| {},
        )
        .map_err(|e| format!("{e:#}"))?;
        // PE binaries start with MZ - we should see ourselves at least once.
        if hits.is_empty() {
            return Err("no MZ found in own executable regions".into());
        }
        Ok(())
    });

    // 11. DSL ---------------------------------------------------------------
    let mut host = CliHost::new(Config::load(), lang);
    c.step("dsl: 'who am i'", || {
        let out = dsl::run(&mut host, "who am i")?;
        if out.contains("memforge") {
            Ok(())
        } else {
            Err(format!("unexpected: {out}"))
        }
    });
    c.step("dsl: 'покажи процессы'", || {
        let out = dsl::run(&mut host, "покажи процессы")?;
        if out.lines().count() > 3 {
            Ok(())
        } else {
            Err("too few processes".into())
        }
    });
    c.step("dsl: 'sys'", || {
        let out = dsl::run(&mut host, "sys")?;
        if out.contains("ram") || out.contains("os") {
            Ok(())
        } else {
            Err(format!("unexpected: {out}"))
        }
    });
    c.step("dsl: 'help'", || {
        let out = dsl::run(&mut host, "help")?;
        if out.contains("grab") && out.contains("hunt") {
            Ok(())
        } else {
            Err("help text incomplete".into())
        }
    });
    c.step("dsl: 'hash <dump>'", || {
        let p = dump_path.display().to_string();
        let out = dsl::run(&mut host, &format!("hash \"{p}\""))?;
        if out.contains("sha256") {
            Ok(())
        } else {
            Err(format!("unexpected: {out}"))
        }
    });
    c.step("dsl: 'sniff <dump>'", || {
        let p = dump_path.display().to_string();
        let out = dsl::run(&mut host, &format!("sniff \"{p}\""))?;
        if out.contains("entropy") || out.contains("regions") {
            Ok(())
        } else {
            Err(format!("unexpected: {out}"))
        }
    });
    c.step("dsl: unknown verb is rejected politely", || match dsl::run(
        &mut host,
        "frobnicate 42",
    ) {
        Err(e) if e.contains("help") => Ok(()),
        other => Err(format!("got {other:?}")),
    });

    // 12. Process table -----------------------------------------------------
    c.step("sysinfo: process table populated", || {
        let mut sys = sysinfo::System::new();
        system::refresh(&mut sys);
        let users = sysinfo::Users::new_with_refreshed_list();
        let rows = system::proc_rows(&sys, &users);
        if rows.is_empty() {
            Err("no processes".into())
        } else {
            Ok(())
        }
    });

    // Cleanup ---------------------------------------------------------------
    let _ = std::fs::remove_dir_all(&workdir);

    println!();
    println!(
        "SMOKE RESULT: {} passed, {} failed",
        c.passed, c.failed
    );
    if c.failed > 0 {
        bail!("{} smoke step(s) failed", c.failed);
    }
    Ok(())
}
