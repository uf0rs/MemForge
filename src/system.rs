//! Cross-platform system/process snapshots built on `sysinfo`.

use sysinfo::{Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind, Users};

/// Row of the interactive process table.
#[derive(Debug, Clone)]
pub struct ProcRow {
    pub pid: u32,
    pub name: String,
    /// Resident memory in bytes.
    pub mem: u64,
    /// CPU usage in percent (may exceed 100 on multi-core).
    pub cpu: f32,
    pub user: String,
    pub status: String,
    pub exe: String,
}

/// Static-ish system facts for the dashboard.
#[derive(Debug, Clone)]
pub struct SysInfo {
    pub os: String,
    pub kernel: String,
    pub host: String,
    pub arch: String,
    pub cpu: String,
    pub cores: usize,
    pub total_ram: u64,
    pub avail_ram: u64,
    pub used_swap: u64,
    pub total_swap: u64,
    pub global_cpu: f32,
    pub uptime: u64,
}

/// Refresh live counters (processes + memory + cpu), including the owner of
/// each process so the user column is populated.
pub fn refresh(sys: &mut System) {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_user(UpdateKind::OnlyIfNotSet),
    );
    sys.refresh_memory();
    sys.refresh_cpu_usage();
}

/// Like [`refresh`] but waits for a second CPU sample so usage figures are
/// meaningful (used by one-shot CLI commands).
pub fn refresh_measured(sys: &mut System) {
    refresh(sys);
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    refresh(sys);
}

/// Build the process table sorted by memory usage (descending).
pub fn proc_rows(sys: &System, users: &Users) -> Vec<ProcRow> {
    let mut rows: Vec<ProcRow> = sys
        .processes()
        .values()
        .map(|p| proc_row(p, users))
        .collect();
    rows.sort_by_key(|p| std::cmp::Reverse(p.mem));
    rows
}

fn proc_row(p: &Process, users: &Users) -> ProcRow {
    let user = p
        .user_id()
        .and_then(|uid| users.list().iter().find(|u| u.id() == uid))
        .map(|u| u.name().to_string())
        .unwrap_or_else(|| "-".into());
    ProcRow {
        pid: p.pid().as_u32(),
        name: p.name().to_string_lossy().into_owned(),
        mem: p.memory(),
        cpu: p.cpu_usage(),
        user,
        status: format!("{:?}", p.status()),
        exe: p.exe().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

/// Collect current system facts.
pub fn snapshot(sys: &System) -> SysInfo {
    let brand = sys.cpus().first().map(|c| c.brand().to_string()).unwrap_or_else(|| "unknown".into());
    SysInfo {
        os: System::long_os_version().unwrap_or_else(|| std::env::consts::OS.to_string()),
        kernel: System::kernel_version().unwrap_or_default(),
        host: System::host_name().unwrap_or_default(),
        arch: std::env::consts::ARCH.to_string(),
        cpu: brand,
        cores: sys.cpus().len(),
        total_ram: sys.total_memory(),
        avail_ram: sys.available_memory(),
        used_swap: sys.used_swap(),
        total_swap: sys.total_swap(),
        global_cpu: sys.global_cpu_usage(),
        uptime: System::uptime(),
    }
}

/// Format a byte count with binary units.
pub fn fmt_bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} {}", UNITS[i])
    } else {
        format!("{v:.2} {}", UNITS[i])
    }
}

/// Format seconds as `1d 02h 03m`.
pub fn fmt_uptime(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    if d > 0 {
        format!("{d}d {h:02}h {m:02}m")
    } else if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m {}s", secs % 60)
    }
}
