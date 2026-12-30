//! MemForge - cross-platform memory dumper with a professional TUI and an
//! informal command language.
//!
//! Entry point: CLI parsing (clap), first-run language selection, elevation
//! prompt, then either a CLI subcommand or the full TUI.

mod analysis;
mod app;
mod cli;
mod compare;
mod config;
mod dsl;
mod dsl_host;
mod dumper;
mod i18n;
mod integrity;
mod journal;
mod platform;
mod search;
mod smoke;
mod system;
mod ui;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};
use config::{Config, Lang};
use crossterm::event::{DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io::{IsTerminal, Write};
use std::time::Duration;

fn main() -> std::process::ExitCode {
    let code = real_main();
    std::process::ExitCode::from(code as u8)
}

fn real_main() -> i32 {
    let cli = Cli::parse();
    let mut cfg = Config::load();

    if let Some(code) = &cli.lang {
        match Lang::from_code(code) {
            Some(l) => cfg.lang = Some(l),
            None => {
                eprintln!("unknown language '{code}' (expected ru, en or fr)");
                return 2;
            }
        }
    }
    if let Some(dir) = &cli.dump_dir {
        cfg.dump_dir = dir.clone();
    }

    // CLI subcommands need a language up-front; ask on stdin when possible.
    if cfg.lang.is_none() && cli.cmd.is_some() {
        cfg.lang = Some(prompt_language_cli());
        let _ = cfg.save();
    }

    let entering_tui = cli.cmd.is_none();

    // Offer elevation before the TUI starts (skip with --no-admin-prompt).
    if entering_tui && !cli.no_admin_prompt && !platform::is_elevated() {
        println!("{}", banner_line());
        println!("!  administrator rights are not available.");
        println!("   memory dumps of other processes need them.");
        println!();
        if confirm("restart with administrator rights? [y/N] ") {
            match platform::relaunch_elevated(&[]) {
                Ok(_) => return 0,
                Err(e) => {
                    println!("elevation failed ({e:#}) - continuing without rights.");
                }
            }
        }
        println!("continuing without elevation.\n");
    }

    match cli.cmd {
        Some(Command::Smoke) => {
            let lang = cfg.lang.unwrap_or(Lang::En);
            match smoke::run(lang) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("smoke failed: {e:#}");
                    1
                }
            }
        }
        Some(cmd) => {
            let lang = cfg.lang.unwrap_or(Lang::En);
            cli::run(cmd, cfg, lang)
        }
        None => match run_tui(cfg) {
            Ok(()) => 0,
            Err(e) => {
                disable_raw_mode().ok();
                eprintln!("fatal: {e:#}");
                1
            }
        },
    }
}

fn banner_line() -> String {
    format!(
        "MEMFORGE v{} - cross-platform memory dumper",
        env!("CARGO_PKG_VERSION")
    )
}

/// Ask for a language on the console (CLI mode / non-TUI first run).
fn prompt_language_cli() -> Lang {
    if !std::io::stdin().is_terminal() {
        return Lang::En;
    }
    println!("MEMFORGE - choose your interface language:");
    println!("  [1] EN English");
    println!("  [2] RU Русский");
    println!("  [3] FR Français");
    print!("choice (1/2/3, default 1): ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return Lang::En;
    }
    match line.trim() {
        "2" | "ru" => Lang::Ru,
        "3" | "fr" => Lang::Fr,
        _ => Lang::En,
    }
}

fn confirm(prompt: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    print!("{prompt}");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    matches!(
        line.trim().to_lowercase().as_str(),
        "y" | "yes" | "д" | "да"
    )
}

// --- TUI ------------------------------------------------------------------

type Term = Terminal<CrosstermBackend<std::io::Stdout>>;

fn run_tui(cfg: Config) -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut application = app::App::new(cfg);
    let result = event_loop(&mut terminal, &mut application);

    // Persist settings and history collected during the session.
    let _ = application.cfg.save();
    save_history(&application.history);

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    result
}

fn event_loop(terminal: &mut Term, application: &mut app::App) -> Result<()> {
    loop {
        terminal.draw(|f| ui::draw(f, application))?;

        if crossterm::event::poll(Duration::from_millis(100))? {
            let ev = crossterm::event::read()?;
            match ev {
                Event::Key(key) if key.kind == KeyEventKind::Press => application.on_key(key),
                Event::Mouse(mouse) => application.on_mouse(mouse),
                _ => {}
            }
        }

        application.tick();
        if !application.running {
            break;
        }
    }
    Ok(())
}

fn save_history(items: &[journal::HistItem]) {
    let path = config::config_dir().join("history.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    if let Ok(text) = serde_json::to_string_pretty(items) {
        std::fs::write(path, text).ok();
    }
}
