//! `DslHost` implementation for the TUI: the informal language drives the
//! same workers and state the graphical screens use.

use crate::app::{App, WorkerMsg};
use crate::config::Lang;
use crate::dsl::{self, DslHost, HuntTarget};
use crate::dumper::RegionFilter;
use crate::journal::Level;
use crate::search;
use std::path::PathBuf;
use std::thread;

impl DslHost for App {
    fn dsl_list_procs(&mut self) -> Result<String, String> {
        self.refresh_procs();
        let mut out = String::new();
        out.push_str(&format!(
            "{:>7}  {:<24} {:>10} {:>7}  {:<12} {}\n",
            "PID", "NAME", "MEMORY", "CPU%", "USER", "STATUS"
        ));
        for p in self.procs.iter().take(40) {
            out.push_str(&format!(
                "{:>7}  {:<24} {:>10} {:>7.1}  {:<12} {}\n",
                p.pid,
                truncate(&p.name, 24),
                crate::system::fmt_bytes(p.mem),
                p.cpu,
                truncate(&p.user, 12),
                p.status
            ));
        }
        if self.procs.len() > 40 {
            out.push_str(&format!("... and {} more\n", self.procs.len() - 40));
        }
        out.push_str(&format!("total: {} processes\n", self.procs.len()));
        Ok(out)
    }

    fn dsl_list_regions(&mut self, pid: u32) -> Result<String, String> {
        let regions = crate::platform::list_regions(pid).map_err(|e| format!("{e:#}"))?;
        let mut out = String::new();
        let readable = regions.iter().filter(|r| r.readable).count();
        out.push_str(&format!(
            "pid {pid}: {} regions, {} readable, {}\n",
            regions.len(),
            readable,
            crate::system::fmt_bytes(regions.iter().map(|r| r.size).sum())
        ));
        out.push_str(&format!(
            "{:>18} {:>10} {:<5} {:<8} {}\n",
            "BASE", "SIZE", "PERM", "KIND", "LABEL"
        ));
        for r in regions.iter().filter(|r| r.readable).take(50) {
            out.push_str(&format!(
                "{:>18} {:>10} {:<5} {:<8} {}\n",
                format!("{:#x}", r.base),
                crate::system::fmt_bytes(r.size),
                r.perms(),
                r.kind,
                r.label
            ));
        }
        let hidden = readable.saturating_sub(50);
        if hidden > 0 {
            out.push_str(&format!("... {hidden} more readable regions\n"));
        }
        self.regions = regions;
        self.regions_for = Some(pid);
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
        self.dumper.out_path = path.display().to_string();
        self.dumper.filter = filter;
        self.start_dump(Some(pid));
        Ok(format!(
            "grabbing pid {pid} ({name}) -> {} (filter: {})",
            path.display(),
            filter.label()
        ))
    }

    fn dsl_peek(&mut self, pid: u32, addr: u64, len: usize) -> Result<String, String> {
        let handle =
            crate::platform::ProcHandle::open(pid).map_err(|e| format!("{e:#}"))?;
        let mut buf = vec![0u8; len];
        let n = handle
            .read(addr, &mut buf)
            .map_err(|e| format!("{e:#}"))?;
        buf.truncate(n);
        if n == 0 {
            return Err(format!("nothing readable at {addr:#x} (pid {pid})"));
        }
        let mut out = String::new();
        out.push_str(&format!("peek pid {pid} @ {addr:#x} - {n} bytes\n"));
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
                "  {:08x}  {:<47}  |{}|\n",
                addr + (i * 16) as u64,
                hex,
                ascii
            ));
        }
        Ok(out)
    }

    fn dsl_hunt(&mut self, target: HuntTarget, pattern: &str) -> Result<String, String> {
        // Validate the pattern up-front so the user gets instant feedback.
        search::parse_pattern(pattern).map_err(|e| e.to_string())?;
        let scope = match &target {
            HuntTarget::Process(pid) => format!("pid {pid}"),
            HuntTarget::Dump(p) | HuntTarget::Raw(p) => p.clone(),
        };
        self.start_hunt(target, pattern);
        Ok(format!("hunting '{pattern}' in {scope} - results below..."))
    }

    fn dsl_sniff(&mut self, path: &str) -> Result<String, String> {
        let p = PathBuf::from(path);
        if !p.exists() {
            return Err(format!("no such file: {path}"));
        }
        self.analysis.path_a = path.to_string();
        self.start_analyze(path.to_string());
        Ok(format!("sniffing {path} - analysis below..."))
    }

    fn dsl_twin(&mut self, a: &str, b: &str) -> Result<String, String> {
        for p in [a, b] {
            if !PathBuf::from(p).exists() {
                return Err(format!("no such file: {p}"));
            }
        }
        self.analysis.path_a = a.to_string();
        self.analysis.path_b = b.to_string();
        self.start_compare();
        Ok(format!("comparing\n  A: {a}\n  B: {b} - result below..."))
    }

    fn dsl_hash(&mut self, path: &str) -> Result<String, String> {
        let p = PathBuf::from(path);
        if !p.exists() {
            return Err(format!("no such file: {path}"));
        }
        let tx = self.tx.clone();
        let path_owned = p.clone();
        thread::spawn(move || match crate::integrity::file_report(&path_owned) {
            Ok((size, hash)) => {
                let _ = tx.send(WorkerMsg::Console(format!(
                    "sha256({}) = {hash}\nsize = {} bytes",
                    path_owned.display(),
                    size
                )));
            }
            Err(e) => {
                let _ = tx.send(WorkerMsg::Console(format!("! {e:#}")));
            }
        });
        Ok(format!("hashing {path} - result below..."))
    }

    fn dsl_status(&self) -> String {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        let e = if self.elevated { "yes (full rights)" } else { "no" };
        format!(
            "memforge {}\n\
             process : {} ({})\n\
             os      : {os}/{arch}\n\
             rights  : administrator {e}\n\
             language: {}\n\
             uptime  : {}",
            env!("CARGO_PKG_VERSION"),
            std::process::id(),
            self.target
                .as_ref()
                .map(|t| format!("targeting {} pid {}", t.name, t.pid))
                .unwrap_or_else(|| "no target selected".into()),
            self.lang.code(),
            crate::system::fmt_uptime(self.started.elapsed().as_secs()),
        )
    }

    fn dsl_sys(&self) -> String {
        let i = self.sys_info();
        format!(
            "os      : {}\n\
             host    : {} ({})\n\
             cpu     : {} x {} cores\n\
             ram     : {} / {} ({} free)\n\
             swap    : {} / {}\n\
             cpu load: {:.1}%\n\
             uptime  : {}",
            i.os,
            i.host,
            i.arch,
            i.cpu,
            i.cores,
            crate::system::fmt_bytes(i.total_ram - i.avail_ram),
            crate::system::fmt_bytes(i.total_ram),
            crate::system::fmt_bytes(i.avail_ram),
            crate::system::fmt_bytes(i.used_swap),
            crate::system::fmt_bytes(i.total_swap),
            i.global_cpu,
            crate::system::fmt_uptime(i.uptime),
        )
    }

    fn dsl_lang(&mut self, lang: Lang) -> Result<String, String> {
        self.lang = lang;
        self.cfg.lang = Some(lang);
        self.cfg
            .save()
            .map_err(|e| format!("cannot save config: {e}"))?;
        self.journal.info("i18n", format!("language -> {}", lang.code()));
        Ok(format!(
            "interface language: {} {} ({})",
            lang.flag(),
            lang.code(),
            lang.native_name()
        ))
    }

    fn dsl_export(&mut self, what: &str, path: &str, fmt: &str) -> Result<String, String> {
        let out = PathBuf::from(path);
        match what {
            "analysis" | "анализ" => {
                let Some(result) = self.analysis.result.clone() else {
                    return Err("nothing analysed yet - run `sniff <dump>` first".into());
                };
                crate::analysis::export(&result, out.as_path(), fmt)
                    .map_err(|e| format!("{e:#}"))?;
                Ok(format!("analysis exported to {}", out.display()))
            }
            "compare" | "сравнение" => {
                let Some(cmp) = self.analysis.comparison.clone() else {
                    return Err("nothing compared yet - run `twin a vs b` first".into());
                };
                crate::compare::export(&cmp, out.as_path(), fmt)
                    .map_err(|e| format!("{e:#}"))?;
                Ok(format!("comparison exported to {}", out.display()))
            }
            "search" | "поиск" | "hits" => {
                if self.search.hits.is_empty() {
                    return Err("no hits yet - run `hunt ...` first".into());
                }
                use std::io::Write;
                let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
                if fmt == "csv" {
                    writeln!(f, "address,hex,ascii").map_err(|e| e.to_string())?;
                    for h in &self.search.hits {
                        let (hx, asc) = search::hit_preview(h);
                        writeln!(f, "{:#x},\"{hx}\",\"{asc}\"", h.address)
                            .map_err(|e| e.to_string())?;
                    }
                } else {
                    let doc: Vec<serde_json::Value> = self
                        .search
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
                Ok(format!(
                    "{} hits exported to {}",
                    self.search.hits.len(),
                    out.display()
                ))
            }
            other => Err(format!(
                "export what? analysis | compare | search (got '{other}')"
            )),
        }
    }

    fn dsl_forget(&mut self) -> Result<String, String> {
        let mut h = crate::journal::History::load();
        h.clear();
        self.history.clear();
        self.journal.info("history", "forgotten");
        Ok("history wiped - i forgot everything you did.".into())
    }

    fn dsl_clear(&mut self) {
        self.console.lines.clear();
    }

    fn dsl_help(&self) -> String {
        let header = match self.lang {
            Lang::Ru => "команды memforge (просто пиши как говоришь):\n\n",
            Lang::Fr => "commandes memforge (ecris comme tu parles) :\n\n",
            Lang::En => "memforge commands (just type like you talk):\n\n",
        };
        let footer = match self.lang {
            Lang::Ru => "\nподсказка: `me` = этот процесс, `->` = куда сохранить, `vs` = сравнить.",
            Lang::Fr => "\nastuce : `me` = ce processus, `->` = ou sauver, `vs` = comparer.",
            Lang::En => "\ntip: `me` = this process, `->` = save where, `vs` = compare.",
        };
        format!("{header}{}{footer}", dsl::help_text())
    }

    fn dsl_quit(&mut self) {
        self.running = false;
        self.toast(Level::Info, "bye - see you next dump");
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let t: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{t}...")
    }
}
