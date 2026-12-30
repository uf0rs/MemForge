//! Non-interactive CLI mode (clap): scripting, CI and the `smoke` self-test.

use crate::app::WorkerMsg;
use crate::config::{Config, Lang};
use crate::dsl::{self, DslHost, HuntTarget};
use crate::dumper::{self, DumpOptions, RegionFilter};
use crate::journal::Level;
use crate::platform;
use crate::search::{self, Hit};
use crate::system;
use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "memforge",
    version,
    about = "Cross-platform memory dumper with a TUI and an informal command language",
    long_about = None
)]
pub struct Cli {
    /// Interface language: ru, en, fr
    #[arg(long, short = 'L')]
    pub lang: Option<String>,

    /// Skip the elevation prompt at startup
    #[arg(long)]
    pub no_admin_prompt: bool,

    /// Force a specific dump directory
    #[arg(long)]
    pub dump_dir: Option<String>,

    #[command(subcommand)]
    pub cmd: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// List running processes
    List {
        /// Filter by name, pid or path
        #[arg(long, short)]
        filter: Option<String>,
    },
    /// Show system information
    Info,
    /// Dump memory of a process into an .mfdp file
    Dump {
        /// Target pid
        pid: u32,
        /// Output path (default: dump dir + generated name)
        #[arg(long, short)]
        out: Option<String>,
        /// Region filter: all, private, exec, rw, image
        #[arg(long, default_value = "all")]
        regions: String,
    },
    /// Analyse a dump file
    Analyze {
        /// Path to an .mfdp dump
        path: String,
        /// Also export the report: json | csv | md
        #[arg(long)]
        export: Option<String>,
    },
    /// Compare two dumps
    Compare {
        /// First dump
        a: String,
        /// Second dump
        b: String,
    },
    /// Search a byte pattern in live memory or in a file
    Search {
        /// Pattern: `48 8B ?? 40`, `488B??40`, `"ascii"`
        pattern: String,
        /// Live process pid
        #[arg(long)]
        pid: Option<u32>,
        /// Dump file to scan
        #[arg(long)]
        file: Option<String>,
    },
    /// Print the SHA-256 of a file
    Hash {
        /// File path
        path: String,
    },
    /// Run one or more DSL commands (the informal language)
    Dsl {
        /// Command text, e.g. "grab me regions exec -> \"x.mfdp\""
        command: Vec<String>,
    },
    /// Run the built-in self test
    Smoke,
}

/// Execute a CLI subcommand. Returns the process exit code.
pub fn run(cmd: Command, cfg: Config, lang: Lang) -> i32 {
    let mut host = CliHost::new(cfg, lang);
    let result = match cmd {
        Command::List { filter } => cmd_list(&mut host, filter.as_deref()),
        Command::Info => cmd_info(&mut host),
        Command::Dump { pid, out, regions } => cmd_dump(&mut host, pid, out.as_deref(), &regions),
        Command::Analyze { path, export } => cmd_analyze(&mut host, &path, export.as_deref()),
        Command::Compare { a, b } => cmd_compare(&mut host, &a, &b),
        Command::Search {
            pattern,
            pid,
            file,
        } => cmd_search(&mut host, &pattern, pid, file.as_deref()),
        Command::Hash { path } => cmd_hash(&mut host, &path),
        Command::Dsl { command } => {
            let text = command.join(" ");
            match dsl::run(&mut host, &text) {
                Ok(out) => {
                    if !out.is_empty() {
                        println!("{out}");
                    }
                    Ok(())
                }
                Err(e) => Err(anyhow::anyhow!(e)),
            }
        }
        Command::Smoke => crate::smoke::run(lang),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    }
}

fn cmd_list(host: &mut CliHost, filter: Option<&str>) -> Result<()> {
    let out = host.dsl_list_procs().map_err(anyhow::Error::msg)?;
    if let Some(f) = filter {
        let f = f.to_lowercase();
        for line in out.lines() {
            if line.to_lowercase().contains(&f) {
                println!("{line}");
            }
        }
    } else {
        println!("{out}");
    }
    Ok(())
}

fn cmd_info(host: &mut CliHost) -> Result<()> {
    println!("{}", host.dsl_status());
    println!();
    println!("{}", host.dsl_sys());
    Ok(())
}

fn cmd_dump(host: &mut CliHost, pid: u32, out: Option<&str>, regions: &str) -> Result<()> {
    let filter = RegionFilter::from_label(regions)
        .ok_or_else(|| anyhow::anyhow!("unknown region filter '{regions}'"))?;
    let name = host
        .procs
        .iter()
        .find(|p| p.pid == pid)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "process".into());
    let path = match out {
        Some(p) => PathBuf::from(p),
        None => host.default_dump_path(pid, &name),
    };
    let opts = DumpOptions {
        pid,
        name,
        filter,
        out: path.clone(),
        chunk: host.cfg.chunk_bytes(),
        max_total: None,
    };
    println!(
        "dumping pid {} (filter {}) -> {}",
        pid,
        filter.label(),
        path.display()
    );
    let mut last = 0u64;
    let stats = dumper::dump(&opts, |p| {
        if p.done - last >= 64 * 1024 * 1024 || p.done == p.total {
            last = p.done;
            if p.total > 0 {
                eprint!(
                    "\r  {} / {} ({:.1}%)",
                    system::fmt_bytes(p.done),
                    system::fmt_bytes(p.total),
                    p.done as f64 / p.total as f64 * 100.0
                );
            }
        }
    })?;
    eprintln!();
    println!(
        "done: {} regions, {} bytes, {} ms skipped={}",
        stats.regions,
        system::fmt_bytes(stats.bytes),
        stats.elapsed_ms,
        system::fmt_bytes(stats.skipped)
    );
    println!("sha256: {}", stats.sha256);
    let _ = host;
    Ok(())
}

fn cmd_analyze(host: &mut CliHost, path: &str, export: Option<&str>) -> Result<()> {
    let a = crate::analysis::analyze(PathBuf::from(path).as_path())?;
    println!("file      : {}", a.path);
    println!("process   : {} (pid {})", a.name, a.pid);
    println!("regions   : {}", a.region_count);
    println!("size      : {}", system::fmt_bytes(a.total_bytes));
    println!("entropy   : {:.3} bits/byte", a.entropy);
    println!("strings   : {}", a.strings.len());
    println!(
        "footer    : {}",
        if a.footer_ok { "verified [ok]" } else { "MISMATCH [x]" }
    );
    println!("sha256    : {}", a.sha256);
    println!("\ntop regions by size:");
    for r in a.regions.iter().take(10) {
        println!(
            "  {:#014x}  {:>10}  {}  ent={:.2}",
            r.vaddr,
            system::fmt_bytes(r.size),
            r.perms,
            r.entropy
        );
    }
    if let Some(fmt) = export {
        let ext = match fmt {
            "csv" => "csv",
            "md" => "md",
            _ => "json",
        };
        let out = PathBuf::from(path).with_extension(format!("report.{ext}"));
        crate::analysis::export(&a, out.as_path(), fmt)?;
        println!("report exported: {}", out.display());
    }
    host.analysis = Some(a);
    Ok(())
}

fn cmd_compare(host: &mut CliHost, a: &str, b: &str) -> Result<()> {
    let c = crate::compare::compare(
        PathBuf::from(a).as_path(),
        PathBuf::from(b).as_path(),
        |_, _| {},
    )?;
    println!("A         : {} (pid {})", c.a, c.pid_a);
    println!("B         : {} (pid {})", c.b, c.pid_b);
    println!("identical : {}", c.same);
    println!("modified  : {}", c.modified);
    println!("only in A : {}", c.only_a);
    println!("only in B : {}", c.only_b);
    println!("changed   : {}", system::fmt_bytes(c.changed_bytes));
    let changed: Vec<_> = c
        .deltas
        .iter()
        .filter(|d| d.state != crate::compare::DeltaState::Same)
        .take(15)
        .collect();
    if !changed.is_empty() {
        println!("\nchanged regions:");
        for d in changed {
            println!(
                "  {:#014x}  {:<8}  A={}  B={}",
                d.vaddr,
                d.state.label(),
                d.size_a.map(system::fmt_bytes).unwrap_or_else(|| "-".into()),
                d.size_b.map(system::fmt_bytes).unwrap_or_else(|| "-".into()),
            );
        }
    }
    host.comparison = Some(c);
    Ok(())
}

fn cmd_search(
    host: &mut CliHost,
    pattern: &str,
    pid: Option<u32>,
    file: Option<&str>,
) -> Result<()> {
    let pat = search::parse_pattern(pattern)?;
    let mut hits: Vec<Hit> = match (pid, file) {
        (Some(pid), _) => {
            search::scan_process(pid, &pat, None, host.cfg.max_matches, &mut |_, _| {})?
        }
        (_, Some(f)) => {
            let p = PathBuf::from(f);
            let reader = dumper::DumpReader::open(&p)?;
            drop(reader);
            search::scan_dump(&p, &pat, host.cfg.max_matches, &mut |_, _| {})?
        }
        _ => bail!("specify --pid for live memory or --file for a dump"),
    };
    hits.truncate(50);
    println!("{} hits (showing up to 50):", hits.len());
    for h in &hits {
        let (hex, ascii) = search::hit_preview(h);
        println!("  {:#014x}  {hex}  |{ascii}|", h.address);
    }
    host.hits = hits;
    Ok(())
}

fn cmd_hash(host: &mut CliHost, path: &str) -> Result<()> {
    let (size, hash) = crate::integrity::file_report(PathBuf::from(path).as_path())?;
    println!("file  : {path}");
    println!("size  : {size} bytes");
    println!("sha256: {hash}");
    let _ = host;
    Ok(())
}

// --- CLI DSL host ---------------------------------------------------------

/// [`DslHost`] backed by the real subsystems, printing plain text.
pub struct CliHost {
    pub cfg: Config,
    pub lang: Lang,
    pub procs: Vec<system::ProcRow>,
    pub elevated: bool,
    pub analysis: Option<crate::analysis::DumpAnalysis>,
    pub comparison: Option<crate::compare::Comparison>,
    pub hits: Vec<Hit>,
    pub history: Vec<crate::journal::HistItem>,
}

impl CliHost {
    pub fn new(cfg: Config, lang: Lang) -> Self {
        let mut sys = sysinfo::System::new();
        system::refresh_measured(&mut sys);
        let users = sysinfo::Users::new_with_refreshed_list();
        let procs = system::proc_rows(&sys, &users);
        Self {
            cfg,
            lang,
            procs,
            elevated: platform::is_elevated(),
            analysis: None,
            comparison: None,
            hits: Vec::new(),
            history: Vec::new(),
        }
    }

    fn default_dump_path(&self, pid: u32, name: &str) -> PathBuf {
        let safe: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(24)
            .collect();
        let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
        PathBuf::from(&self.cfg.dump_dir).join(format!("{safe}_{pid}_{ts}.mfdp"))
    }
}

impl DslHost for CliHost {
    fn dsl_list_procs(&mut self) -> Result<String, String> {
        let mut sys = sysinfo::System::new();
        system::refresh_measured(&mut sys);
        let users = sysinfo::Users::new_with_refreshed_list();
        self.procs = system::proc_rows(&sys, &users);
        let mut out = String::new();
        out.push_str(&format!(
            "{:>7}  {:<24} {:>10} {:>7}  {}\n",
            "PID", "NAME", "MEMORY", "CPU%", "USER"
        ));
        for p in self.procs.iter().take(40) {
            out.push_str(&format!(
                "{:>7}  {:<24} {:>10} {:>7.1}  {}\n",
                p.pid,
                p.name.chars().take(24).collect::<String>(),
                system::fmt_bytes(p.mem),
                p.cpu,
                p.user
            ));
        }
        if self.procs.len() > 40 {
            out.push_str(&format!("... {} more\n", self.procs.len() - 40));
        }
        Ok(out)
    }

    fn dsl_list_regions(&mut self, pid: u32) -> Result<String, String> {
        let regions = platform::list_regions(pid).map_err(|e| format!("{e:#}"))?;
        let mut out = String::new();
        out.push_str(&format!(
            "pid {pid}: {} regions, {} readable\n",
            regions.len(),
            regions.iter().filter(|r| r.readable).count()
        ));
        for r in regions.iter().filter(|r| r.readable).take(30) {
            out.push_str(&format!(
                "  {:#014x}  {:>10}  {}  {:<8} {}\n",
                r.base,
                system::fmt_bytes(r.size),
                r.perms(),
                r.kind,
                r.label
            ));
        }
        Ok(out)
    }

    fn dsl_grab(
        &mut self,
        pid: u32,
        filter: RegionFilter,
        out: Option<String>,
    ) -> Result<String, String> {
        let name = self
            .procs
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "process".into());
        let path = match out {
            Some(p) => PathBuf::from(p),
            None => self.default_dump_path(pid, &name),
        };
        let opts = DumpOptions {
            pid,
            name: name.clone(),
            filter,
            out: path.clone(),
            chunk: self.cfg.chunk_bytes(),
            max_total: None,
        };
        match dumper::dump(&opts, |_| {}) {
            Ok(stats) => Ok(format!(
                "dumped {} regions, {} bytes -> {}\nsha256: {}",
                stats.regions,
                system::fmt_bytes(stats.bytes),
                path.display(),
                stats.sha256
            )),
            Err(e) => Err(format!("{e:#}")),
        }
    }

    fn dsl_peek(&mut self, pid: u32, addr: u64, len: usize) -> Result<String, String> {
        let handle = platform::ProcHandle::open(pid).map_err(|e| format!("{e:#}"))?;
        let mut buf = vec![0u8; len];
        let n = handle
            .read(addr, &mut buf)
            .map_err(|e| format!("{e:#}"))?;
        buf.truncate(n);
        let mut out = format!("peek pid {pid} @ {addr:#x} - {n} bytes\n");
        for (i, chunk) in buf.chunks(16).enumerate() {
            let hex: String = chunk
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(" ");
            let ascii: String = chunk
                .iter()
                .map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' })
                .collect();
            out.push_str(&format!(
                "  {:08x}  {hex:<47}  |{ascii}|\n",
                addr + (i * 16) as u64
            ));
        }
        Ok(out)
    }

    fn dsl_hunt(&mut self, target: HuntTarget, pattern: &str) -> Result<String, String> {
        let pat = search::parse_pattern(pattern).map_err(|e| e.to_string())?;
        let hits = match &target {
            HuntTarget::Process(pid) => {
                search::scan_process(*pid, &pat, None, self.cfg.max_matches, &mut |_, _| {})
                    .map_err(|e| format!("{e:#}"))?
            }
            HuntTarget::Dump(p) => search::scan_dump(
                PathBuf::from(p).as_path(),
                &pat,
                self.cfg.max_matches,
                &mut |_, _| {},
            )
            .map_err(|e| format!("{e:#}"))?,
            HuntTarget::Raw(p) => search::scan_raw_file(
                PathBuf::from(p).as_path(),
                &pat,
                self.cfg.max_matches,
                &mut |_, _| {},
            )
            .map_err(|e| format!("{e:#}"))?,
        };
        let mut out = format!("{} hits for '{}':\n", hits.len(), pat.display());
        for h in hits.iter().take(30) {
            let (hex, ascii) = search::hit_preview(h);
            out.push_str(&format!("  {:#014x}  {hex}  |{ascii}|\n", h.address));
        }
        self.hits = hits;
        Ok(out)
    }

    fn dsl_sniff(&mut self, path: &str) -> Result<String, String> {
        let a = crate::analysis::analyze(PathBuf::from(path).as_path())
            .map_err(|e| format!("{e:#}"))?;
        let mut out = format!(
            "{} (pid {}): {} regions, {}, entropy {:.3}, strings {}, footer {}\n",
            a.name,
            a.pid,
            a.region_count,
            system::fmt_bytes(a.total_bytes),
            a.entropy,
            a.strings.len(),
            if a.footer_ok { "OK" } else { "MISMATCH" }
        );
        for r in a.regions.iter().take(5) {
            out.push_str(&format!(
                "  {:#014x}  {:>10}  {}  ent={:.2}\n",
                r.vaddr,
                system::fmt_bytes(r.size),
                r.perms,
                r.entropy
            ));
        }
        self.analysis = Some(a);
        Ok(out)
    }

    fn dsl_twin(&mut self, a: &str, b: &str) -> Result<String, String> {
        let c = crate::compare::compare(
            PathBuf::from(a).as_path(),
            PathBuf::from(b).as_path(),
            |_, _| {},
        )
        .map_err(|e| format!("{e:#}"))?;
        let out = format!(
            "{} same, {} modified, {} only-A, {} only-B, {} changed",
            c.same,
            c.modified,
            c.only_a,
            c.only_b,
            system::fmt_bytes(c.changed_bytes)
        );
        self.comparison = Some(c);
        Ok(out)
    }

    fn dsl_hash(&mut self, path: &str) -> Result<String, String> {
        let (size, hash) =
            crate::integrity::file_report(PathBuf::from(path).as_path())
                .map_err(|e| format!("{e:#}"))?;
        Ok(format!("sha256({path}) = {hash}\nsize = {size} bytes"))
    }

    fn dsl_status(&self) -> String {
        format!(
            "memforge {}\nos = {}/{}\nadmin = {}\nlanguage = {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            if self.elevated { "yes" } else { "no" },
            self.lang.code(),
        )
    }

    fn dsl_sys(&self) -> String {
        let mut sys = sysinfo::System::new();
        system::refresh_measured(&mut sys);
        let info = system::snapshot(&sys);
        format!(
            "os = {}\nhost = {} ({})\ncpu = {} x {}\nram = {} / {}\nload = {:.1}%\nuptime = {}",
            info.os,
            info.host,
            info.arch,
            info.cpu,
            info.cores,
            system::fmt_bytes(info.total_ram - info.avail_ram),
            system::fmt_bytes(info.total_ram),
            info.global_cpu,
            system::fmt_uptime(info.uptime),
        )
    }

    fn dsl_lang(&mut self, lang: Lang) -> Result<String, String> {
        self.lang = lang;
        self.cfg.lang = Some(lang);
        self.cfg
            .save()
            .map_err(|e| format!("cannot save config: {e}"))?;
        Ok(format!(
            "language: {} {} ({})",
            lang.flag(),
            lang.code(),
            lang.native_name()
        ))
    }

    fn dsl_export(&mut self, what: &str, path: &str, fmt: &str) -> Result<String, String> {
        let out = PathBuf::from(path);
        match what {
            "analysis" | "анализ" => {
                let a = self
                    .analysis
                    .as_ref()
                    .ok_or("nothing analysed yet - run `sniff <dump>` first")?;
                crate::analysis::export(a, out.as_path(), fmt).map_err(|e| format!("{e:#}"))?;
                Ok(format!("exported to {}", out.display()))
            }
            "compare" | "сравнение" => {
                let c = self
                    .comparison
                    .as_ref()
                    .ok_or("nothing compared yet - run `twin a vs b` first")?;
                crate::compare::export(c, out.as_path(), fmt).map_err(|e| format!("{e:#}"))?;
                Ok(format!("exported to {}", out.display()))
            }
            "search" | "поиск" | "hits" => {
                if self.hits.is_empty() {
                    return Err("no hits yet".into());
                }
                use std::io::Write;
                let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
                if fmt == "csv" {
                    writeln!(f, "address,hex,ascii").map_err(|e| e.to_string())?;
                    for h in &self.hits {
                        let (hx, asc) = search::hit_preview(h);
                        writeln!(f, "{:#x},\"{hx}\",\"{asc}\"", h.address)
                            .map_err(|e| e.to_string())?;
                    }
                } else {
                    let doc: Vec<serde_json::Value> = self
                        .hits
                        .iter()
                        .map(|h| {
                            let (hx, asc) = search::hit_preview(h);
                            serde_json::json!({
                                "address": format!("{:#x}", h.address),
                                "hex": hx,
                                "ascii": asc,
                            })
                        })
                        .collect();
                    serde_json::to_writer_pretty(&mut f, &doc).map_err(|e| e.to_string())?;
                }
                Ok(format!("exported to {}", out.display()))
            }
            other => Err(format!("unknown export target '{other}'")),
        }
    }

    fn dsl_forget(&mut self) -> Result<String, String> {
        let mut h = crate::journal::History::load();
        h.clear();
        self.history.clear();
        Ok("history forgotten".into())
    }

    fn dsl_clear(&mut self) {
        // nothing to clear in non-interactive mode
    }

    fn dsl_help(&self) -> String {
        crate::dsl::help_text().to_string()
    }

    fn dsl_quit(&mut self) {
        // no-op in CLI
    }
}

/// Wait briefly for an async worker message (used by tests/smoke).
#[allow(dead_code)]
pub fn drain_console(rx: &std::sync::mpsc::Receiver<WorkerMsg>, ms: u64) -> Vec<String> {
    let mut out = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_millis(ms);
    while std::time::Instant::now() < deadline {
        match rx.try_recv() {
            Ok(WorkerMsg::Console(t)) => out.push(t),
            Ok(_) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
    out
}

/// Channel helper kept for symmetry with the TUI worker path.
#[allow(dead_code)]
pub fn channel_pair() -> (
    std::sync::mpsc::Sender<WorkerMsg>,
    std::sync::mpsc::Receiver<WorkerMsg>,
) {
    channel()
}

/// Journal level used by CLI diagnostics.
#[allow(dead_code)]
pub fn cli_level() -> Level {
    Level::Info
}
