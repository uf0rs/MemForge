//! Application state, worker orchestration and keyboard handling for the TUI.

use crate::analysis::{self, DumpAnalysis};
use crate::compare::{self, Comparison};
use crate::config::{Config, Lang};
use crate::dsl::{self, HuntTarget};
use crate::dumper::{self, DumpOptions, DumpProgress, DumpStats, RegionFilter};
use crate::integrity;
use crate::journal::{HistItem, Journal, Level};
use crate::platform::{self, MemRegion};
use crate::search::{self, Hit};
use crate::system::{self, ProcRow, SysInfo};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{System, Users};

// --- screens --------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Processes,
    Dumper,
    Search,
    Analysis,
    Console,
    Logs,
    Settings,
    About,
}

impl Screen {
    pub const ALL: [Screen; 9] = [
        Screen::Dashboard,
        Screen::Processes,
        Screen::Dumper,
        Screen::Search,
        Screen::Analysis,
        Screen::Console,
        Screen::Logs,
        Screen::Settings,
        Screen::About,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Screen {
        Self::ALL[i % Self::ALL.len()]
    }

    /// i18n key for the tab title.
    pub fn title_key(self) -> &'static str {
        match self {
            Screen::Dashboard => "tab.dashboard",
            Screen::Processes => "tab.processes",
            Screen::Dumper => "tab.dumper",
            Screen::Search => "tab.search",
            Screen::Analysis => "tab.analysis",
            Screen::Console => "tab.console",
            Screen::Logs => "tab.logs",
            Screen::Settings => "tab.settings",
            Screen::About => "tab.about",
        }
    }
}

// --- worker messages ------------------------------------------------------

#[derive(Debug, Clone)]
pub enum WorkerMsg {
    /// (label, done, total)
    Progress(&'static str, u64, u64),
    /// Append a block of text to the DSL console.
    Console(String),
    /// Operation finished successfully (label, human text).
    Done(&'static str, String),
    /// Operation failed (label, error text).
    Fail(&'static str, String),
    /// Region list arrived for a process.
    Regions(u32, Vec<MemRegion>),
    DumpFinished(Box<DumpStats>),
    DumpFailed(String),
    AnalysisFinished(Box<DumpAnalysis>),
    CompareFinished(Box<Comparison>),
    SearchFinished(Vec<Hit>),
}

/// UI toast notification.
pub struct Toast {
    pub level: Level,
    pub text: String,
    pub born: Instant,
}

/// Which screen field is being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// No editing.
    Off,
    /// Editing screen field #0.
    F0,
}

impl Field {
    pub fn is_on(self) -> bool {
        self != Field::Off
    }
}

// --- mouse support --------------------------------------------------------

/// Something the user can click. Rects are registered during rendering
/// (`App::clicks` is cleared at the start of every frame) and hit-tested in
/// reverse order, so overlays naturally win.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickAction {
    Screen(Screen),
    PickLang(usize),
    CloseHelp,
    DismissToast(usize),
    Proc(usize),
    FilterFocus,
    DumperFilter(RegionFilter),
    DumperPathFocus,
    DumperRun,
    DumperVerify,
    DumperRefresh,
    SearchScope(u8),
    SearchPatternFocus,
    SearchTargetFocus,
    SearchRun,
    SearchExport(&'static str),
    SearchClear,
    AnalysisPathFocus(usize),
    AnalysisRun,
    AnalysisCompare,
    AnalysisLatest,
    AnalysisVerify,
    AnalysisExport(&'static str),
    RegionSel(usize),
    LogSel(usize),
    SettingsRow(usize),
    ConsoleFocus,
    ConsoleBlur,
    /// Pick a row of the `/` completion popup.
    ConsoleSuggest(usize),
}

// --- sub-state ------------------------------------------------------------

pub struct DumperState {
    pub out_path: String,
    pub filter: RegionFilter,
    pub field: Field,
    pub progress: Option<DumpProgress>,
    pub last: Option<DumpStats>,
    pub recent: Vec<(PathBuf, u64)>,
    pub verifying: bool,
}

pub struct SearchState {
    pub pattern: String,
    pub target: String,
    /// 0 = live process, 1 = dump file, 2 = raw file.
    pub scope: u8,
    pub field: Field,
    pub active: usize,
    pub scroll: usize,
    pub hits: Vec<Hit>,
    pub progress: Option<(u64, u64)>,
    pub note: String,
}

pub struct AnalysisState {
    pub path_a: String,
    pub path_b: String,
    pub field: Field,
    pub active: usize,
    pub result: Option<DumpAnalysis>,
    pub comparison: Option<Comparison>,
    pub progress: Option<(u64, u64)>,
    pub region_sel: usize,
    pub note: String,
}

pub struct ConsoleState {
    pub lines: Vec<String>,
    pub input: String,
    pub editing: bool,
    pub history: Vec<String>,
    pub hist_idx: usize,
    /// Lines scrolled up from the bottom (0 = follow the newest output).
    pub scroll: usize,
    /// Selected row in the `/` completion popup.
    pub suggest_sel: usize,
}

// --- the app --------------------------------------------------------------

pub struct App {
    pub cfg: Config,
    pub lang: Lang,
    pub need_lang: bool,
    pub running: bool,
    pub screen: Screen,
    pub show_help: bool,
    pub help_scroll: u16,

    pub sys: System,
    pub users: Users,
    pub procs: Vec<ProcRow>,
    pub proc_sel: usize,
    pub filter: String,
    pub filter_editing: bool,
    pub regions: Vec<MemRegion>,
    pub regions_for: Option<u32>,
    pub regions_note: String,
    pub target: Option<ProcRow>,

    pub journal: Journal,
    pub history: Vec<HistItem>,
    pub toasts: Vec<Toast>,
    pub elevated: bool,

    pub tx: Sender<WorkerMsg>,
    pub rx: Receiver<WorkerMsg>,
    pub op: Option<(&'static str, Instant)>,

    pub dumper: DumperState,
    pub search: SearchState,
    pub analysis: AnalysisState,
    pub console: ConsoleState,

    pub logs_sel: usize,
    pub settings_sel: usize,
    pub picker_sel: usize,
    pub tick: u64,
    pub started: Instant,
    pub last_refresh: Instant,

    /// Clickable regions registered while drawing the current frame.
    pub clicks: Vec<(Rect, ClickAction)>,
    /// Last known mouse position - drives hover highlighting.
    pub mouse: Option<(u16, u16)>,
    /// Double-click detection for the process table.
    last_proc_click: Option<(Instant, usize)>,
}

const REFRESH_EVERY: Duration = Duration::from_millis(1000);

impl App {
    pub fn new(cfg: Config) -> Self {
        let lang = cfg.lang.unwrap_or(Lang::En);
        let need_lang = cfg.lang.is_none();
        let mut sys = System::new();
        system::refresh(&mut sys);
        let users = Users::new_with_refreshed_list();
        let mut journal = Journal::new();
        journal.set_min_level(Level::from_name(&cfg.log_level));
        let elevated = platform::is_elevated();

        let history = crate::journal::History::load();
        let hist_items = history.items().to_vec();
        drop(history);

        let dump_dir = cfg.dump_dir.clone();
        let recent = dumper::list_dumps(PathBuf::from(&dump_dir).as_path());

        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = Self {
            cfg,
            lang,
            need_lang,
            running: true,
            screen: Screen::Dashboard,
            show_help: false,
            help_scroll: 0,
            sys,
            users,
            procs: Vec::new(),
            proc_sel: 0,
            filter: String::new(),
            filter_editing: false,
            regions: Vec::new(),
            regions_for: None,
            regions_note: String::new(),
            target: None,
            journal,
            history: hist_items,
            toasts: Vec::new(),
            elevated,
            tx,
            rx,
            op: None,
            dumper: DumperState {
                out_path: String::new(),
                filter: RegionFilter::All,
                field: Field::Off,
                progress: None,
                last: None,
                recent,
                verifying: false,
            },
            search: SearchState {
                pattern: "4D 5A".into(),
                target: String::new(),
                scope: 0,
                field: Field::Off,
                active: 0,
                scroll: 0,
                hits: Vec::new(),
                progress: None,
                note: String::new(),
            },
            analysis: AnalysisState {
                path_a: String::new(),
                path_b: String::new(),
                field: Field::Off,
                active: 0,
                result: None,
                comparison: None,
                progress: None,
                region_sel: 0,
                note: String::new(),
            },
            console: ConsoleState {
                lines: Vec::new(),
                input: String::new(),
                editing: !need_lang,
                history: Vec::new(),
                hist_idx: 0,
                scroll: 0,
                suggest_sel: 0,
            },
            logs_sel: 0,
            settings_sel: 0,
            picker_sel: 0,
            tick: 0,
            started: Instant::now(),
            last_refresh: Instant::now(),
            clicks: Vec::new(),
            mouse: None,
            last_proc_click: None,
        };
        app.refresh_procs();
        app.push_sys_banner();
        app
    }

    fn push_sys_banner(&mut self) {
        let e = if self.elevated { "yes" } else { "no" };
        self.journal.info(
            "boot",
            format!(
                "memforge {} started | os={} | elevated={e}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS
            ),
        );
        if !self.elevated {
            self.journal.warn(
                "boot",
                "no administrator rights - some processes/regions will be inaccessible",
            );
        }
    }

    // --- helpers ----------------------------------------------------------

    pub fn t(&self, key: &str) -> String {
        crate::i18n::t(self.lang, key)
    }

    pub fn tf(&self, key: &str, args: &[&str]) -> String {
        crate::i18n::tr(self.lang, key, args)
    }

    pub fn toast(&mut self, level: Level, text: impl Into<String>) {
        self.toasts.push(Toast {
            level,
            text: text.into(),
            born: Instant::now(),
        });
        if self.toasts.len() > 6 {
            self.toasts.remove(0);
        }
    }

    /// Append an entry to the persisted operation history.
    pub fn record(&mut self, action: &str, details: &str, ok: bool) {
        if self.history.len() >= 500 {
            self.history.remove(0);
        }
        self.history.push(HistItem {
            ts: chrono::Local::now(),
            action: action.to_string(),
            details: details.to_string(),
            ok,
        });
    }

    pub fn refresh_procs(&mut self) {
        system::refresh(&mut self.sys);
        self.procs = system::proc_rows(&self.sys, &self.users);
        if self.proc_sel >= self.procs.len() {
            self.proc_sel = self.procs.len().saturating_sub(1);
        }
        self.last_refresh = Instant::now();
    }

    pub fn filtered_procs(&self) -> Vec<&ProcRow> {
        let f = self.filter.to_lowercase();
        if f.is_empty() {
            self.procs.iter().collect()
        } else {
            self.procs
                .iter()
                .filter(|p| {
                    p.name.to_lowercase().contains(&f)
                        || p.pid.to_string().contains(&f)
                        || p.exe.to_lowercase().contains(&f)
                })
                .collect()
        }
    }

    pub fn selected_proc(&self) -> Option<&ProcRow> {
        self.filtered_procs().get(self.proc_sel).copied()
    }

    pub fn sys_info(&self) -> SysInfo {
        system::snapshot(&self.sys)
    }

    fn start_op(&mut self, label: &'static str) {
        self.op = Some((label, Instant::now()));
    }

    // --- mouse ------------------------------------------------------------

    /// Register a clickable region for the current frame.
    pub fn register_click(&mut self, rect: Rect, action: ClickAction) {
        self.clicks.push((rect, action));
    }

    fn hit_test(&self, x: u16, y: u16) -> Option<ClickAction> {
        self.clicks
            .iter()
            .rev()
            .find(|(r, _)| {
                x >= r.x
                    && x < r.x.saturating_add(r.width)
                    && y >= r.y
                    && y < r.y.saturating_add(r.height)
            })
            .map(|(_, a)| a.clone())
    }

    /// Handle a mouse event.
    pub fn on_mouse(&mut self, ev: MouseEvent) {
        // Track the cursor for hover highlighting.
        match ev.kind {
            MouseEventKind::Moved
            | MouseEventKind::Drag(_)
            | MouseEventKind::Down(_)
            | MouseEventKind::Up(_) => self.mouse = Some((ev.column, ev.row)),
            _ => {}
        }
        match ev.kind {
            MouseEventKind::ScrollUp => self.wheel(-1),
            MouseEventKind::ScrollDown => self.wheel(1),
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(action) = self.hit_test(ev.column, ev.row) {
                    self.click(action);
                }
            }
            _ => {}
        }
    }

    /// Is the mouse cursor currently over `rect`?
    pub fn hovered(&self, rect: Rect) -> bool {
        match self.mouse {
            Some((x, y)) => {
                x >= rect.x
                    && x < rect.x.saturating_add(rect.width)
                    && y >= rect.y
                    && y < rect.y.saturating_add(rect.height)
            }
            None => false,
        }
    }

    /// Mouse wheel: scrolls or adjusts depending on the active screen.
    fn wheel(&mut self, delta: i32) {
        if self.show_help {
            if delta > 0 {
                self.help_scroll = self.help_scroll.saturating_add(3);
            } else {
                self.help_scroll = self.help_scroll.saturating_sub(3);
            }
            return;
        }
        if self.need_lang {
            let n = 3i32;
            self.picker_sel = (self.picker_sel as i32 + delta).rem_euclid(n) as usize;
            return;
        }
        match self.screen {
            Screen::Processes => {
                let count = self.filtered_procs().len();
                if count > 0 {
                    let next = (self.proc_sel as i32 + delta).clamp(0, count as i32 - 1);
                    self.proc_sel = next as usize;
                }
            }
            Screen::Logs => {
                // `logs_sel` counts lines up from the newest entry:
                // wheel down -> newer, wheel up -> older.
                if delta > 0 {
                    self.logs_sel = self.logs_sel.saturating_sub(1);
                } else if self.logs_sel + 1 < self.journal.len() {
                    self.logs_sel += 1;
                }
            }
            Screen::Search => self.search_scroll(delta),
            Screen::Analysis => {
                if let Some(a) = &self.analysis.result {
                    let n = a.regions.len();
                    let next =
                        (self.analysis.region_sel as i32 + delta).clamp(0, n.saturating_sub(1) as i32);
                    self.analysis.region_sel = next as usize;
                }
            }
            Screen::Console => {
                // `scroll` counts lines up from the bottom.
                if delta > 0 {
                    self.console.scroll = self.console.scroll.saturating_sub(3);
                } else {
                    self.console.scroll = self.console.scroll.saturating_add(3);
                }
            }
            Screen::Settings => self.settings_adjust(delta),
            _ => {}
        }
    }

    /// Execute a registered click action.
    fn click(&mut self, action: ClickAction) {
        match action {
            ClickAction::Screen(s) => {
                if !self.need_lang {
                    self.screen = s;
                }
            }
            ClickAction::PickLang(i) => {
                self.picker_sel = i;
                self.apply_picker();
            }
            ClickAction::CloseHelp => {
                self.show_help = false;
                self.help_scroll = 0;
            }
            ClickAction::DismissToast(i) => {
                if i < self.toasts.len() {
                    self.toasts.remove(i);
                }
            }
            ClickAction::Proc(i) => {
                let count = self.filtered_procs().len();
                if i >= count {
                    return;
                }
                let now = Instant::now();
                let double = self
                    .last_proc_click
                    .map(|(t, idx)| idx == i && now.duration_since(t) < Duration::from_millis(500))
                    .unwrap_or(false);
                self.proc_sel = i;
                self.last_proc_click = Some((now, i));
                if double {
                    self.select_target();
                }
            }
            ClickAction::FilterFocus => self.filter_editing = true,
            ClickAction::DumperFilter(f) => self.dumper.filter = f,
            ClickAction::DumperPathFocus => self.dumper.field = Field::F0,
            ClickAction::DumperRun => self.start_dump(None),
            ClickAction::DumperVerify => self.verify_dump(None),
            ClickAction::DumperRefresh => {
                self.dumper.recent = dumper::list_dumps(PathBuf::from(&self.cfg.dump_dir).as_path());
                self.toast(Level::Info, self.t("toast.refreshed"));
            }
            ClickAction::SearchScope(s) => self.search.scope = s,
            ClickAction::SearchPatternFocus => {
                self.search.active = 0;
                self.search.field = Field::F0;
            }
            ClickAction::SearchTargetFocus => {
                self.search.active = 1;
                self.search.field = Field::F0;
            }
            ClickAction::SearchRun => self.run_search(),
            ClickAction::SearchExport(fmt) => self.export_hits(fmt),
            ClickAction::SearchClear => {
                self.search.hits.clear();
                self.search.note.clear();
            }
            ClickAction::AnalysisPathFocus(i) => {
                self.analysis.active = i;
                self.analysis.field = Field::F0;
            }
            ClickAction::AnalysisRun => {
                let p = self.analysis.path_a.clone();
                self.start_analyze(p);
            }
            ClickAction::AnalysisCompare => self.start_compare(),
            ClickAction::AnalysisLatest => self.analysis_latest(),
            ClickAction::AnalysisVerify => self.verify_dump(None),
            ClickAction::AnalysisExport(fmt) => self.export_analysis(fmt),
            ClickAction::RegionSel(i) => self.analysis.region_sel = i,
            ClickAction::LogSel(i) => {
                let total = self.journal.len();
                if i < total {
                    self.logs_sel = total - 1 - i;
                }
            }
            ClickAction::SettingsRow(i) => {
                if self.settings_sel == i {
                    self.settings_adjust(1);
                } else {
                    self.settings_sel = i;
                }
            }
            ClickAction::ConsoleFocus => self.console.editing = true,
            ClickAction::ConsoleBlur => {
                self.console.editing = false;
                self.console.suggest_sel = 0;
            }
            ClickAction::ConsoleSuggest(i) => {
                self.console.editing = true;
                self.accept_suggestion(i, false);
            }
        }
    }

    /// Apply the highlighted language in the first-run picker.
    pub fn apply_picker(&mut self) {
        let lang = Lang::ALL[self.picker_sel];
        self.lang = lang;
        self.cfg.lang = Some(lang);
        self.need_lang = false;
        self.console.editing = true;
        match self.cfg.save() {
            Ok(()) => {
                self.journal.info("i18n", format!("language set to {}", lang.code()));
                self.toast(Level::Ok, self.t("toast.lang_set"));
            }
            Err(e) => self.toast(Level::Error, format!("config: {e}")),
        }
    }

    /// Take the highlighted process as the dump/search target.
    pub fn select_target(&mut self) {
        if let Some(p) = self.selected_proc().cloned() {
            self.target = Some(p.clone());
            self.journal
                .info("select", format!("target = {} (pid {})", p.name, p.pid));
            self.toast(
                Level::Info,
                self.tf("toast.target_set", &[&p.pid.to_string(), &p.name]),
            );
            self.load_regions(p.pid);
            if self.dumper.out_path.is_empty() {
                self.dumper.out_path = self.default_dump_path(p.pid, &p.name).display().to_string();
            }
        }
    }

    /// Analyse the newest dump in the dump directory.
    pub fn analysis_latest(&mut self) {
        let newest = dumper::list_dumps(PathBuf::from(&self.cfg.dump_dir).as_path());
        if let Some((p, _)) = newest.first() {
            self.analysis.path_a = p.display().to_string();
            self.start_analyze(p.display().to_string());
        } else {
            self.toast(Level::Warn, self.t("toast.no_dumps_dir"));
        }
    }

    // --- periodic work ----------------------------------------------------

    pub fn tick(&mut self) {
        self.tick += 1;

        // Drain worker messages.
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_worker(msg);
        }

        // Expire toasts.
        let now = Instant::now();
        self.toasts
            .retain(|t| now.duration_since(t.born) < Duration::from_secs(6));

        // Refresh live data once a second while watching processes/dashboard.
        if self.last_refresh.elapsed() >= REFRESH_EVERY
            && matches!(self.screen, Screen::Processes | Screen::Dashboard)
            && self.op.is_none()
            && !self.need_lang
        {
            let sel_pid = self.selected_proc().map(|p| p.pid);
            self.refresh_procs();
            if let Some(pid) = sel_pid {
                if let Some(i) = self.filtered_procs().iter().position(|p| p.pid == pid) {
                    self.proc_sel = i;
                }
            }
        }
    }

    fn handle_worker(&mut self, msg: WorkerMsg) {
        match msg {
            WorkerMsg::Progress(label, done, total) => {
                if self.op.map(|(l, _)| l) != Some(label) {
                    self.op = Some((label, Instant::now()));
                }
                match label {
                    "dump" => {
                        if let Some(p) = self.dumper.progress.as_mut() {
                            p.done = done;
                            p.total = total;
                        } else {
                            self.dumper.progress = Some(DumpProgress {
                                done,
                                total,
                                ..Default::default()
                            });
                        }
                    }
                    "search" => self.search.progress = Some((done, total)),
                    "analyze" | "compare" => self.analysis.progress = Some((done, total)),
                    _ => {}
                }
            }
            WorkerMsg::Console(text) => {
                if !text.is_empty() {
                    for line in text.lines() {
                        self.console.lines.push(line.to_string());
                    }
                    self.console.scroll = 0;
                }
            }
            WorkerMsg::Done(label, text) => {
                self.op = None;
                self.journal.ok(label, text.clone());
                self.toast(Level::Ok, text);
            }
            WorkerMsg::Fail(label, text) => {
                self.op = None;
                self.journal.error(label, text.clone());
                self.toast(Level::Error, text);
            }
            WorkerMsg::Regions(pid, regions) => {
                self.regions_note = format!("{} regions", regions.len());
                self.regions = regions;
                self.regions_for = Some(pid);
                self.journal.info(
                    "regions",
                    format!("loaded {} regions for pid {pid}", self.regions.len()),
                );
            }
            WorkerMsg::DumpFinished(stats) => {
                self.op = None;
                self.dumper.progress = None;
                self.dumper.last = Some((*stats).clone());
                self.dumper.recent =
                    dumper::list_dumps(PathBuf::from(&self.cfg.dump_dir).as_path());
                let text = format!(
                    "dumped {} regions ({}{}) in {} ms - {}",
                    stats.regions,
                    system::fmt_bytes(stats.bytes),
                    if stats.skipped > 0 {
                        format!(", {} skipped", system::fmt_bytes(stats.skipped))
                    } else {
                        String::new()
                    },
                    stats.elapsed_ms,
                    stats.path.display()
                );
                self.journal.ok("dump", &text);
                self.record("dump", &text, true);
                self.console.lines.push(format!("+ {text}"));
                self.console
                    .lines
                    .push(format!("  sha256: {}", stats.sha256));
                self.console.scroll = 0;
                self.toast(Level::Ok, text);
            }
            WorkerMsg::DumpFailed(err) => {
                self.op = None;
                self.dumper.progress = None;
                self.journal.error("dump", &err);
                self.record("dump", &err, false);
                self.toast(Level::Error, err.clone());
                self.console.lines.push(format!("! {err}"));
                self.console.scroll = 0;
            }
            WorkerMsg::AnalysisFinished(a) => {
                self.op = None;
                self.analysis.progress = None;
                let text = format!(
                    "analysis of {} (pid {}): {} regions, {} bytes, entropy {:.3}, footer {}",
                    a.name,
                    a.pid,
                    a.region_count,
                    system::fmt_bytes(a.total_bytes),
                    a.entropy,
                    if a.footer_ok { "OK" } else { "BROKEN" }
                );
                self.journal.ok("analyze", &text);
                self.record("analyze", &text, a.footer_ok);
                self.toast(Level::Ok, text.clone());
                self.console.lines.push(format!("+ {text}"));
                self.console.scroll = 0;
                self.analysis.result = Some(*a);
                self.analysis.region_sel = 0;
            }
            WorkerMsg::CompareFinished(c) => {
                self.op = None;
                self.analysis.progress = None;
                let text = format!(
                    "compare: {} same, {} modified, {} only-A, {} only-B ({} changed)",
                    c.same,
                    c.modified,
                    c.only_a,
                    c.only_b,
                    system::fmt_bytes(c.changed_bytes)
                );
                self.journal.ok("compare", &text);
                self.record("compare", &text, true);
                self.toast(Level::Ok, text.clone());
                self.console.lines.push(format!("+ {text}"));
                self.console.scroll = 0;
                self.analysis.comparison = Some(*c);
            }
            WorkerMsg::SearchFinished(hits) => {
                self.op = None;
                self.search.progress = None;
                let total = hits.len();
                let text = format!("hunt finished: {total} hits");
                self.journal.ok("search", &text);
                self.record("search", &text, true);
                self.toast(Level::Ok, text.clone());
                self.console.lines.push(format!("+ {text}"));
                for h in hits.iter().take(20) {
                    let (hx, asc) = search::hit_preview(h);
                    self.console
                        .lines
                        .push(format!("  {:#014x}  {hx}  |{asc}|", h.address));
                }
                if total > 20 {
                    self.console
                        .lines
                        .push(format!("  ... {} more (see the Search screen)", total - 20));
                }
                self.console.scroll = 0;
                self.search.hits = hits;
                self.search.note = String::new();
            }
        }
    }

    // --- operations -------------------------------------------------------

    /// Load the memory map of `pid` in the background.
    pub fn load_regions(&mut self, pid: u32) {
        self.regions_note = "loading...".into();
        let tx = self.tx.clone();
        thread::spawn(move || match platform::list_regions(pid) {
            Ok(regions) => {
                let _ = tx.send(WorkerMsg::Regions(pid, regions));
            }
            Err(e) => {
                let _ = tx.send(WorkerMsg::Fail("regions", format!("pid {pid}: {e:#}")));
            }
        });
    }

    /// Start dumping the current target (or explicit pid).
    pub fn start_dump(&mut self, pid: Option<u32>) {
        let (pid, name) = match pid {
            Some(p) => {
                let n = self
                    .procs
                    .iter()
                    .find(|x| x.pid == p)
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| "process".into());
                (p, n)
            }
            None => match self.target.clone() {
                Some(t) => (t.pid, t.name),
                None => {
                    self.toast(Level::Warn, self.t("toast.no_target"));
                    return;
                }
            },
        };
        let out = if self.dumper.out_path.trim().is_empty() {
            self.default_dump_path(pid, &name)
        } else {
            PathBuf::from(self.dumper.out_path.trim())
        };
        let filter = self.dumper.filter;
        let chunk = self.cfg.chunk_bytes();
        self.dumper.out_path = out.display().to_string();
        self.dumper.progress = Some(DumpProgress::default());
        self.start_op("dump");
        self.journal.info(
            "dump",
            format!(
                "dumping pid {pid} ({name}) filter={} -> {}",
                filter.label(),
                out.display()
            ),
        );
        let tx = self.tx.clone();
        thread::spawn(move || {
            let opts = DumpOptions {
                pid,
                name,
                filter,
                out,
                chunk,
                max_total: None,
            };
            let mut last_sent = 0u64;
            let result = dumper::dump(&opts, |p| {
                if p.done - last_sent >= 16 * 1024 * 1024 || p.done == p.total {
                    last_sent = p.done;
                    let _ = tx.send(WorkerMsg::Progress("dump", p.done, p.total));
                }
            });
            match result {
                Ok(stats) => {
                    let _ = tx.send(WorkerMsg::DumpFinished(Box::new(stats)));
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::DumpFailed(format!("{e:#}")));
                }
            }
        });
    }

    pub fn default_dump_path(&self, pid: u32, name: &str) -> PathBuf {
        let safe: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(24)
            .collect();
        let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
        PathBuf::from(&self.cfg.dump_dir).join(format!("{safe}_{pid}_{ts}.mfdp"))
    }

    /// Run a pattern hunt (live process, dump file or raw file).
    pub fn start_hunt(&mut self, target: HuntTarget, pattern_src: &str) {
        let pattern = match search::parse_pattern(pattern_src) {
            Ok(p) => p,
            Err(e) => {
                self.toast(
                    Level::Error,
                    format!("{}: {e}", self.t("toast.bad_pattern")),
                );
                self.journal.error("search", format!("bad pattern: {e}"));
                return;
            }
        };
        let max = self.cfg.max_matches;
        let filter = None;
        self.start_op("search");
        self.search.progress = Some((0, 1));
        self.search.note = self.t("search.running");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = match &target {
                HuntTarget::Process(pid) => search::scan_process(
                    *pid,
                    &pattern,
                    filter,
                    max,
                    &mut |d, t| {
                        let _ = tx.send(WorkerMsg::Progress("search", d, t));
                    },
                ),
                HuntTarget::Dump(path) => search::scan_dump(
                    PathBuf::from(path).as_path(),
                    &pattern,
                    max,
                    &mut |d, t| {
                        let _ = tx.send(WorkerMsg::Progress("search", d, t));
                    },
                ),
                HuntTarget::Raw(path) => search::scan_raw_file(
                    PathBuf::from(path).as_path(),
                    &pattern,
                    max,
                    &mut |d, t| {
                        let _ = tx.send(WorkerMsg::Progress("search", d, t));
                    },
                ),
            };
            match res {
                Ok(hits) => {
                    let _ = tx.send(WorkerMsg::SearchFinished(hits));
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Fail("search", format!("{e:#}")));
                }
            }
        });
    }

    /// Analyse a dump file in the background.
    pub fn start_analyze(&mut self, path: String) {
        if path.trim().is_empty() {
            self.toast(Level::Warn, self.t("toast.need_path"));
            return;
        }
        self.start_op("analyze");
        self.analysis.progress = Some((0, 1));
        self.analysis.note = self.t("analysis.running");
        let tx = self.tx.clone();
        thread::spawn(move || match analysis::analyze(PathBuf::from(&path).as_path()) {
            Ok(a) => {
                let _ = tx.send(WorkerMsg::AnalysisFinished(Box::new(a)));
            }
            Err(e) => {
                let _ = tx.send(WorkerMsg::Fail("analyze", format!("{e:#}")));
            }
        });
    }

    /// Compare two dumps in the background.
    pub fn start_compare(&mut self) {
        let a = self.analysis.path_a.trim().to_string();
        let b = self.analysis.path_b.trim().to_string();
        if a.is_empty() || b.is_empty() {
            self.toast(Level::Warn, self.t("toast.need_two_paths"));
            return;
        }
        self.start_op("compare");
        self.analysis.progress = Some((0, 1));
        self.analysis.note = self.t("analysis.comparing");
        let tx = self.tx.clone();
        thread::spawn(move || {
            match compare::compare(
                PathBuf::from(&a).as_path(),
                PathBuf::from(&b).as_path(),
                |d, t| {
                    let _ = tx.send(WorkerMsg::Progress("compare", d, t));
                },
            ) {
                Ok(c) => {
                    let _ = tx.send(WorkerMsg::CompareFinished(Box::new(c)));
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Fail("compare", format!("{e:#}")));
                }
            }
        });
    }

    /// Export the last analysis.
    pub fn export_analysis(&mut self, fmt: &str) {
        let Some(result) = self.analysis.result.clone() else {
            self.toast(Level::Warn, self.t("toast.no_analysis"));
            return;
        };
        let ext = match fmt {
            "csv" => "csv",
            "md" => "md",
            _ => "json",
        };
        let base = PathBuf::from(&result.path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "dump".into());
        let out = PathBuf::from(&self.cfg.dump_dir).join(format!("{base}_report.{ext}"));
        match analysis::export(&result, out.as_path(), fmt) {
            Ok(()) => {
                let text = format!("exported {} to {}", fmt, out.display());
                self.journal.ok("export", &text);
                self.record("export", &text, true);
                self.toast(Level::Ok, text);
            }
            Err(e) => {
                self.journal.error("export", format!("{e:#}"));
                self.toast(Level::Error, format!("{e:#}"));
            }
        }
    }

    /// Export search hits.
    pub fn export_hits(&mut self, fmt: &str) {
        if self.search.hits.is_empty() {
            self.toast(Level::Warn, self.t("toast.no_hits"));
            return;
        }
        let out = PathBuf::from(&self.cfg.dump_dir).join(format!(
            "hunt_{}.{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S"),
            if fmt == "csv" { "csv" } else { "json" }
        ));
        let res: Result<(), String> = (|| {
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
            Ok(())
        })();
        match res {
            Ok(()) => {
                let text = format!(
                    "{} hits exported to {}",
                    self.search.hits.len(),
                    out.display()
                );
                self.journal.ok("export", &text);
                self.toast(Level::Ok, text);
            }
            Err(e) => {
                self.toast(Level::Error, e);
            }
        }
    }

    /// Verify integrity of the last (or given) dump.
    pub fn verify_dump(&mut self, path: Option<PathBuf>) {
        let path = path.or_else(|| self.dumper.last.as_ref().map(|d| d.path.clone()));
        let Some(path) = path else {
            self.toast(Level::Warn, self.t("toast.no_dump"));
            return;
        };
        self.dumper.verifying = true;
        let tx = self.tx.clone();
        let path2 = path.clone();
        thread::spawn(move || {
            let res = (|| -> Result<(bool, String)> {
                let mut reader = dumper::DumpReader::open(&path2)?;
                let ok = reader.verify()?;
                let (size, hash) = integrity::file_report(&path2)?;
                Ok((
                    ok,
                    format!(
                        "{} | {} bytes | sha256 {} | footer {}",
                        path2.display(),
                        size,
                        hash,
                        if ok { "OK" } else { "MISMATCH" }
                    ),
                ))
            })();
            match res {
                Ok((ok, text)) => {
                    let _ = tx.send(WorkerMsg::Console(text));
                    let _ = tx.send(WorkerMsg::Done(
                        "verify",
                        if ok {
                            "integrity check passed".to_string()
                        } else {
                            "INTEGRITY CHECK FAILED".to_string()
                        },
                    ));
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Fail("verify", format!("{e:#}")));
                }
            }
        });
        self.dumper.verifying = false;
    }

    pub fn save_config(&mut self) {
        match self.cfg.save() {
            Ok(()) => {
                self.journal.info("config", "settings saved");
                self.toast(Level::Ok, self.t("toast.saved"));
            }
            Err(e) => {
                self.journal.error("config", format!("save failed: {e}"));
                self.toast(Level::Error, format!("{e}"));
            }
        }
    }

    // --- keyboard ---------------------------------------------------------

    pub fn on_key(&mut self, key: KeyEvent) {
        // First-run language picker swallows everything.
        if self.need_lang {
            self.picker_key(key);
            return;
        }
        // Help overlay.
        if self.show_help {
            match key.code {
                KeyCode::Esc | KeyCode::Char('?') => {
                    self.show_help = false;
                    self.help_scroll = 0;
                }
                KeyCode::Char('q') => {
                    self.show_help = false;
                    self.help_scroll = 0;
                }
                KeyCode::Down | KeyCode::PageDown => {
                    self.help_scroll = self.help_scroll.saturating_add(3);
                }
                KeyCode::Up | KeyCode::PageUp => {
                    self.help_scroll = self.help_scroll.saturating_sub(3);
                }
                _ => {}
            }
            return;
        }

        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Console has its own editing model.
        if self.screen == Screen::Console {
            if self.console.editing {
                self.console_key(key, ctrl);
                return;
            }
        } else if self.screen == Screen::Processes && self.filter_editing {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => self.filter_editing = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char('u') if ctrl => self.filter.clear(),
                KeyCode::Char(c) => self.filter.push(c),
                _ => {}
            }
            return;
        } else if self.field_editing() {
            self.text_field_key(key, ctrl);
            return;
        }

        // Global keys.
        match key.code {
            KeyCode::Char('c') if ctrl => {
                self.running = false;
                return;
            }
            KeyCode::Char('q') => {
                self.running = false;
                return;
            }
            KeyCode::Tab => {
                let i = (self.screen.index() + 1) % Screen::ALL.len();
                self.screen = Screen::from_index(i);
                return;
            }
            KeyCode::BackTab => {
                let i = (self.screen.index() + Screen::ALL.len() - 1) % Screen::ALL.len();
                self.screen = Screen::from_index(i);
                return;
            }
            KeyCode::Char('?') => {
                self.show_help = true;
                self.help_scroll = 0;
                return;
            }
            KeyCode::F(n) => {
                let idx = n.saturating_sub(1) as usize;
                if idx < Screen::ALL.len() {
                    self.screen = Screen::from_index(idx);
                }
                return;
            }
            _ => {}
        }

        // Screen-specific keys.
        match self.screen {
            Screen::Dashboard => self.dashboard_key(key),
            Screen::Processes => self.processes_key(key),
            Screen::Dumper => self.dumper_key(key),
            Screen::Search => self.search_key(key),
            Screen::Analysis => self.analysis_key(key),
            Screen::Console => self.console_key(key, ctrl),
            Screen::Logs => self.logs_key(key),
            Screen::Settings => self.settings_key(key),
            Screen::About => {}
        }
    }

    fn picker_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Left => {
                self.picker_sel = (self.picker_sel + 2) % 3;
            }
            KeyCode::Down | KeyCode::Right => {
                self.picker_sel = (self.picker_sel + 1) % 3;
            }
            KeyCode::Char('1') => self.picker_sel = 0,
            KeyCode::Char('2') => self.picker_sel = 1,
            KeyCode::Char('3') => self.picker_sel = 2,
            KeyCode::Char('q') | KeyCode::Esc if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.running = false;
            }
            KeyCode::Enter => self.apply_picker(),
            _ => {}
        }
    }

    // Does the current screen have an active text field?
    fn field_editing(&self) -> bool {
        match self.screen {
            Screen::Processes => false, // uses filter_editing below
            Screen::Dumper => self.dumper.field.is_on(),
            Screen::Search => self.search.field.is_on(),
            Screen::Analysis => self.analysis.field.is_on(),
            _ => false,
        }
    }

    fn text_field_key(&mut self, key: KeyEvent, _ctrl: bool) {
        match self.screen {
            Screen::Dumper => {
                if key.code == KeyCode::Esc || key.code == KeyCode::Enter {
                    self.dumper.field = Field::Off;
                    return;
                }
                edit_text(&mut self.dumper.out_path, key);
            }
            Screen::Search => {
                if key.code == KeyCode::Esc || key.code == KeyCode::Enter {
                    self.search.field = Field::Off;
                    return;
                }
                match self.search.active {
                    0 => edit_text(&mut self.search.pattern, key),
                    _ => edit_text(&mut self.search.target, key),
                }
            }
            Screen::Analysis => {
                if key.code == KeyCode::Esc || key.code == KeyCode::Enter {
                    self.analysis.field = Field::Off;
                    return;
                }
                match self.analysis.active {
                    0 => edit_text(&mut self.analysis.path_a, key),
                    _ => edit_text(&mut self.analysis.path_b, key),
                }
            }
            _ => {}
        }
    }

    fn dashboard_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('r') {
            self.refresh_procs();
            self.toast(Level::Info, self.t("toast.refreshed"));
        }
    }

    fn processes_key(&mut self, key: KeyEvent) {
        let count = self.filtered_procs().len();
        if count == 0 && !matches!(key.code, KeyCode::Char('r') | KeyCode::Char('/')) {
            return;
        }
        match key.code {
            KeyCode::Down => {
                if self.proc_sel + 1 < count {
                    self.proc_sel += 1;
                }
            }
            KeyCode::Up => {
                self.proc_sel = self.proc_sel.saturating_sub(1);
            }
            KeyCode::PageDown => {
                self.proc_sel = (self.proc_sel + 10).min(count.saturating_sub(1));
            }
            KeyCode::PageUp => {
                self.proc_sel = self.proc_sel.saturating_sub(10);
            }
            KeyCode::Home => self.proc_sel = 0,
            KeyCode::End => self.proc_sel = count.saturating_sub(1),
            KeyCode::Enter => self.select_target(),
            KeyCode::Char('/') | KeyCode::Char('e') => {
                self.filter_editing = true;
            }
            KeyCode::Char('r') => {
                self.refresh_procs();
                self.toast(Level::Info, self.t("toast.refreshed"));
            }
            KeyCode::Char('d') => {
                if self.target.is_some() {
                    self.screen = Screen::Dumper;
                } else {
                    self.toast(Level::Warn, self.t("toast.no_target"));
                }
            }
            KeyCode::Char('s') => {
                if let Some(p) = self.selected_proc().cloned() {
                    self.target = Some(p.clone());
                    self.search.target = p.pid.to_string();
                    self.search.scope = 0;
                    self.screen = Screen::Search;
                }
            }
            KeyCode::Char('c') => {
                self.filter.clear();
            }
            _ => {}
        }
    }

    fn dumper_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Left | KeyCode::Right => {
                self.dumper.filter = self.dumper.filter.cycle();
                self.journal.info(
                    "dumper",
                    format!("region filter -> {}", self.dumper.filter.label()),
                );
            }
            KeyCode::Char('e') | KeyCode::Char('/') => {
                self.dumper.field = Field::F0;
            }
            KeyCode::Enter => self.start_dump(None),
            KeyCode::Char('v') => self.verify_dump(None),
            KeyCode::Char('r') => {
                self.dumper.recent =
                    dumper::list_dumps(PathBuf::from(&self.cfg.dump_dir).as_path());
                self.toast(Level::Info, self.t("toast.refreshed"));
            }
            KeyCode::Char('c') => {
                self.dumper.out_path.clear();
            }
            KeyCode::Char('1') => self.dumper.filter = RegionFilter::All,
            KeyCode::Char('2') => self.dumper.filter = RegionFilter::Private,
            KeyCode::Char('3') => self.dumper.filter = RegionFilter::Executable,
            KeyCode::Char('4') => self.dumper.filter = RegionFilter::Writable,
            KeyCode::Char('5') => self.dumper.filter = RegionFilter::Image,
            _ => {}
        }
    }

    fn search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Left => {
                if !self.search.field.is_on() {
                    self.search.active = self.search.active.saturating_sub(1);
                }
            }
            KeyCode::Right => {
                if !self.search.field.is_on() {
                    self.search.active = (self.search.active + 1).min(2);
                }
            }
            KeyCode::Char('e') | KeyCode::Char('/') => {
                self.search.field = Field::F0;
            }
            KeyCode::Char('s') => {
                self.search.scope = (self.search.scope + 1) % 3;
            }
            KeyCode::Enter => self.run_search(),
            KeyCode::Char('c') => {
                self.search.hits.clear();
                self.search.note.clear();
            }
            KeyCode::Char('j') => self.export_hits("json"),
            KeyCode::Char('x') => self.export_hits("csv"),
            KeyCode::Down => self.search_scroll(1),
            KeyCode::Up => self.search_scroll(-1),
            _ => {}
        }
    }

    fn search_scroll(&mut self, delta: i32) {
        let len = self.search.hits.len();
        if len == 0 {
            return;
        }
        let next = (self.search.scroll as i32 + delta).clamp(0, len.saturating_sub(1) as i32);
        self.search.scroll = next as usize;
    }

    pub fn run_search(&mut self) {
        let pattern = self.search.pattern.clone();
        if pattern.trim().is_empty() {
            self.toast(Level::Warn, self.t("toast.need_pattern"));
            return;
        }
        let target = match self.search.scope {
            0 => {
                let pid: Option<u32> = if self.search.target.trim().is_empty() {
                    self.target.as_ref().map(|t| t.pid)
                } else {
                    self.search.target.trim().parse().ok()
                };
                match pid {
                    Some(p) => HuntTarget::Process(p),
                    None => {
                        self.toast(Level::Warn, self.t("toast.no_target"));
                        return;
                    }
                }
            }
            1 => HuntTarget::Dump(self.search.target.trim().to_string()),
            _ => HuntTarget::Raw(self.search.target.trim().to_string()),
        };
        if matches!(&target, HuntTarget::Dump(p) | HuntTarget::Raw(p) if p.is_empty()) {
            self.toast(Level::Warn, self.t("toast.need_path"));
            return;
        }
        self.start_hunt(target, &pattern);
    }

    fn analysis_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Left => {
                if !self.analysis.field.is_on() {
                    self.analysis.active = self.analysis.active.saturating_sub(1);
                }
            }
            KeyCode::Right => {
                if !self.analysis.field.is_on() {
                    self.analysis.active = (self.analysis.active + 1).min(1);
                }
            }
            KeyCode::Char('e') | KeyCode::Char('/') => {
                self.analysis.field = Field::F0;
            }
            KeyCode::Enter => {
                let p = self.analysis.path_a.clone();
                self.start_analyze(p);
            }
            KeyCode::Char('c') => self.start_compare(),
            KeyCode::Char('1') => self.export_analysis("json"),
            KeyCode::Char('2') => self.export_analysis("csv"),
            KeyCode::Char('3') => self.export_analysis("md"),
            KeyCode::Down => {
                if let Some(a) = &self.analysis.result {
                    let n = a.regions.len();
                    if self.analysis.region_sel + 1 < n {
                        self.analysis.region_sel += 1;
                    }
                }
            }
            KeyCode::Up => {
                self.analysis.region_sel = self.analysis.region_sel.saturating_sub(1);
            }
            KeyCode::Char('l') => self.analysis_latest(),
            KeyCode::Char('v') => self.verify_dump(None),
            _ => {}
        }
    }

    fn logs_key(&mut self, key: KeyEvent) {
        match key.code {
            // `logs_sel` counts lines up from the newest entry.
            KeyCode::Up => {
                if self.logs_sel + 1 < self.journal.len() {
                    self.logs_sel += 1;
                }
            }
            KeyCode::Down => {
                self.logs_sel = self.logs_sel.saturating_sub(1);
            }
            KeyCode::Char('x') => {
                self.journal.clear();
                self.logs_sel = 0;
                self.toast(Level::Info, self.t("toast.journal_cleared"));
            }
            KeyCode::Char('X') => {
                let mut h = crate::journal::History::load();
                h.clear();
                self.history.clear();
                self.toast(Level::Info, self.t("toast.history_cleared"));
            }
            _ => {}
        }
    }

    fn settings_key(&mut self, key: KeyEvent) {
        const ROWS: usize = 7;
        match key.code {
            KeyCode::Down => self.settings_sel = (self.settings_sel + 1) % ROWS,
            KeyCode::Up => self.settings_sel = (self.settings_sel + ROWS - 1) % ROWS,
            KeyCode::Left | KeyCode::Right => self.settings_adjust(if key.code == KeyCode::Right {
                1
            } else {
                -1
            }),
            KeyCode::Enter => self.settings_adjust(1),
            KeyCode::Char('s') => self.save_config(),
            KeyCode::Char('l') => {
                let idx = Lang::ALL.iter().position(|l| *l == self.lang).unwrap_or(0);
                self.lang = Lang::ALL[(idx + 1) % 3];
                self.cfg.lang = Some(self.lang);
                self.save_config();
            }
            _ => {}
        }
    }

    fn settings_adjust(&mut self, delta: i32) {
        match self.settings_sel {
            0 => {
                // language
                let idx = Lang::ALL.iter().position(|l| *l == self.lang).unwrap_or(0);
                let n = Lang::ALL.len() as i32;
                let next = (idx as i32 + delta).rem_euclid(n) as usize;
                self.lang = Lang::ALL[next];
                self.cfg.lang = Some(self.lang);
            }
            1 => {
                // dump dir presets: cycles between Documents and config dir
                let docs = crate::config::default_dump_dir();
                let alt = crate::config::config_dir().join("dumps");
                self.cfg.dump_dir = if self.cfg.dump_dir == docs {
                    alt.display().to_string()
                } else {
                    docs.display().to_string()
                };
                let _ = self.cfg.ensure_dump_dir();
            }
            2 => {
                let v = self.cfg.chunk_mb as i32 + delta;
                self.cfg.chunk_mb = v.clamp(1, 64) as u32;
            }
            3 => {
                let v = self.cfg.max_matches as i32 + delta * 500;
                self.cfg.max_matches = v.clamp(500, 50_000) as usize;
            }
            4 => {
                // log level cycle
                let levels = ["debug", "info", "warn", "error"];
                let cur = levels
                    .iter()
                    .position(|l| *l == self.cfg.log_level)
                    .unwrap_or(1);
                let next = (cur as i32 + delta).rem_euclid(levels.len() as i32) as usize;
                self.cfg.log_level = levels[next].to_string();
                self.journal
                    .set_min_level(Level::from_name(&self.cfg.log_level));
            }
            5 => {
                self.cfg.animations = !self.cfg.animations;
            }
            6 => {
                // reset to defaults
                let lang = self.lang;
                self.cfg = Config::default();
                self.cfg.lang = Some(lang);
                let _ = self.cfg.ensure_dump_dir();
            }
            _ => {}
        }
        self.save_config_quiet();
    }

    fn save_config_quiet(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.journal.error("config", format!("save failed: {e}"));
        }
    }

    // --- console ----------------------------------------------------------

    fn console_key(&mut self, key: KeyEvent, ctrl: bool) {
        if self.console.editing {
            let n = dsl::completions(&self.console.input).len();
            if n > 0 && self.console.suggest_sel >= n {
                self.console.suggest_sel = n - 1;
            }
            match key.code {
                KeyCode::Esc => {
                    if n > 0 {
                        // First Esc just closes the completion popup.
                        self.console.input.clear();
                    } else {
                        self.console.editing = false;
                    }
                }
                KeyCode::Enter => {
                    if n > 0 {
                        // Run an argument-less command right away; for the
                        // rest, complete the line so arguments can be typed.
                        self.accept_suggestion(self.console.suggest_sel, true);
                    } else {
                        let cmd = std::mem::take(&mut self.console.input);
                        self.execute_console(&cmd);
                    }
                }
                KeyCode::Tab if n > 0 => {
                    self.accept_suggestion(self.console.suggest_sel, false);
                }
                KeyCode::Up if n > 0 => {
                    self.console.suggest_sel = (self.console.suggest_sel + n - 1) % n;
                }
                KeyCode::Down if n > 0 => {
                    self.console.suggest_sel = (self.console.suggest_sel + 1) % n;
                }
                KeyCode::Up => {
                    if !self.console.history.is_empty() {
                        let i = if self.console.hist_idx == 0 {
                            0
                        } else {
                            self.console.hist_idx - 1
                        };
                        self.console.hist_idx = i;
                        self.console.input = self.console.history[i].clone();
                    }
                }
                KeyCode::Down => {
                    if self.console.hist_idx + 1 < self.console.history.len() {
                        self.console.hist_idx += 1;
                        self.console.input =
                            self.console.history[self.console.hist_idx].clone();
                    } else {
                        self.console.hist_idx = self.console.history.len();
                        self.console.input.clear();
                    }
                }
                KeyCode::Char('u') if ctrl => self.console.input.clear(),
                KeyCode::Backspace => {
                    self.console.input.pop();
                }
                KeyCode::Char(c) => self.console.input.push(c),
                _ => {}
            }
            if matches!(key.code, KeyCode::Char(_) | KeyCode::Backspace) {
                self.console.suggest_sel = 0;
            }
        } else {
            match key.code {
                KeyCode::Enter | KeyCode::Char('e') | KeyCode::Char('/') => {
                    self.console.editing = true;
                }
                KeyCode::Down => self.console.scroll = self.console.scroll.saturating_add(3),
                KeyCode::Up => self.console.scroll = self.console.scroll.saturating_sub(3),
                _ => {}
            }
        }
    }

    /// Put the `idx`-th `/` completion into the input line.
    ///
    /// With `run_now`, an argument-less command (like `/help` or `/sys`) is
    /// executed immediately; commands that take arguments stay in the input
    /// with the cursor ready for the arguments.
    fn accept_suggestion(&mut self, idx: usize, run_now: bool) {
        let Some(cmd) = dsl::completions(&self.console.input).get(idx).copied() else {
            return;
        };
        self.console.suggest_sel = 0;
        if cmd.args.is_empty() {
            if run_now {
                let line = cmd.name.to_string();
                self.console.input.clear();
                self.execute_console(&line);
            } else {
                self.console.input = cmd.name.to_string();
            }
        } else {
            self.console.input = format!("{} ", cmd.name);
        }
    }

    /// Execute a DSL line inside the TUI.
    pub fn execute_console(&mut self, cmd: &str) {
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            return;
        }
        self.console.lines.push(format!("> {cmd}"));
        self.console.history.push(cmd.clone());
        self.console.hist_idx = self.console.history.len();
        self.console.scroll = 0;

        // Local commands that must run on the UI side first.
        let lower = cmd.to_lowercase();
        if lower == "clear" || lower == "cls" || lower == "очисти" || lower == "очистить" {
            self.console.lines.clear();
            return;
        }
        if lower == "quit" || lower == "exit" || lower == "выход" {
            self.running = false;
            return;
        }

        match dsl::run(self, &cmd) {
            Ok(text) => {
                if !text.is_empty() {
                    for line in text.lines() {
                        self.console.lines.push(line.to_string());
                    }
                }
                self.console.scroll = 0;
            }
            Err(e) => {
                self.console.lines.push(format!("! {e}"));
                self.journal.warn("dsl", &e);
                self.console.scroll = 0;
            }
        }
    }
}

/// Simple append/backspace text editor for a field.
fn edit_text(buf: &mut String, key: KeyEvent) {
    match key.code {
        KeyCode::Char(c) => buf.push(c),
        KeyCode::Backspace => {
            buf.pop();
        }
        _ => {}
    }
}
