//! TUI shell: layout, status bar, tabs, toasts, help overlay, language picker.

pub mod about;
pub mod analysis;
pub mod console;
pub mod dashboard;
pub mod dumper;
pub mod logs;
pub mod processes;
pub mod search;
pub mod settings;
pub mod theme;

use crate::app::{App, ClickAction, Screen};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Gauge, Paragraph, Wrap};
use ratatui::Frame;
use self::theme as th;

const SPINNER: [&str; 4] = ["-", "\\", "|", "/"];

/// Draw the whole interface.
pub fn draw(f: &mut Frame, app: &mut App) {
    // Click regions are rebuilt every frame.
    app.clicks.clear();

    if app.need_lang {
        picker(f, app);
        return;
    }

    let area = f.area();
    let rows = Layout::vertical([
        Constraint::Length(5),  // status + tabs + operation
        Constraint::Min(6),     // screen
        Constraint::Length(1),  // key hints
        Constraint::Length(1),  // author footer
    ])
    .split(area);

    status_bar(f, rows[0], app);

    match app.screen {
        Screen::Dashboard => dashboard::render(f, rows[1], app),
        Screen::Processes => processes::render(f, rows[1], app),
        Screen::Dumper => dumper::render(f, rows[1], app),
        Screen::Search => search::render(f, rows[1], app),
        Screen::Analysis => analysis::render(f, rows[1], app),
        Screen::Console => console::render(f, rows[1], app),
        Screen::Logs => logs::render(f, rows[1], app),
        Screen::Settings => settings::render(f, rows[1], app),
        Screen::About => about::render(f, rows[1], app),
    }

    hints(f, rows[2], app);
    footer(f, rows[3], app);
    toasts(f, rows[1], app);

    if app.show_help {
        help_overlay(f, area, app);
    }
}

// --- top bar --------------------------------------------------------------

fn status_bar(f: &mut Frame, area: Rect, app: &mut App) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(th::BORDER))
        .style(th::panel_style());
    let inner = block.inner(area);
    f.render_widget(block, area);

    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(inner);

    // Line 1: identity + right-aligned badges.
    let admin = if app.elevated {
        Span::styled(
            " [admin] ",
            Style::default()
                .fg(th::GREEN)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(" [no rights] ", Style::default().fg(th::ORANGE))
    };
    let clock = chrono::Local::now().format("%H:%M:%S").to_string();
    let target = match &app.target {
        Some(t) => Span::styled(
            format!("  * target {} ({})", t.name, t.pid),
            Style::default().fg(th::PURPLE),
        ),
        None => Span::styled("  * target -", th::dim()),
    };
    let line = Line::from(vec![
        Span::styled(
            format!(" + MEMFORGE v{}", env!("CARGO_PKG_VERSION")),
            Style::default()
                .fg(th::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        target,
        Span::raw("   "),
        admin,
        Span::raw("  "),
        Span::styled(format!(" {} ", app.lang.flag()), Style::default().fg(th::TEXT)),
        Span::styled(format!(" {clock} "), th::dim()),
    ]);
    f.render_widget(Paragraph::new(line), rows[0]);

    // Line 2: hand-rendered tabs so every tab is a clickable target.
    let mut x = rows[1].x;
    let end = rows[1].x + rows[1].width;
    let titles: Vec<(Screen, String)> = Screen::ALL
        .iter()
        .map(|s| (*s, app.t(s.title_key())))
        .collect();
    let count = titles.len();
    for (i, (screen, title)) in titles.into_iter().enumerate() {
        let label = format!(" {title} ");
        let w = label.chars().count() as u16;
        if x + w > end {
            break;
        }
        let active = screen == app.screen;
        let rect = Rect {
            x,
            y: rows[1].y,
            width: w,
            height: 1,
        };
        let hovered = app.hovered(rect);
        let style = if active {
            Style::default()
                .fg(th::ACCENT)
                .bg(th::PANEL_ALT)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else if hovered {
            Style::default()
                .fg(th::TEXT)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(th::DIM)
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(label, style))),
            rect,
        );
        app.register_click(rect, ClickAction::Screen(screen));
        x += w;
        if i + 1 < count && x < end {
            f.render_widget(
                Paragraph::new(Line::from(Span::styled("|", th::dim()))),
                Rect {
                    x,
                    y: rows[1].y,
                    width: 1,
                    height: 1,
                },
            );
            x += 1;
        }
    }

    // Line 3: live operation or idle status.
    match op_line(app) {
        Some(line) => f.render_widget(Paragraph::new(line), rows[2]),
        None => {
            let ready = app.t("status.ready");
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    format!(" {ready}"),
                    Style::default().fg(th::GREEN),
                ))),
                rows[2],
            );
        }
    }
}

// --- bottom chrome --------------------------------------------------------

fn hints(f: &mut Frame, area: Rect, app: &App) {
    let key = format!("hint.{}", screen_key(app.screen));
    let text = app.t(&key);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {text}"),
            Style::default().fg(th::DIM).bg(th::PANEL),
        ))),
        area,
    );
}

fn screen_key(s: Screen) -> &'static str {
    match s {
        Screen::Dashboard => "dashboard",
        Screen::Processes => "processes",
        Screen::Dumper => "dumper",
        Screen::Search => "search",
        Screen::Analysis => "analysis",
        Screen::Console => "console",
        Screen::Logs => "logs",
        Screen::Settings => "settings",
        Screen::About => "about",
    }
}

fn footer(f: &mut Frame, area: Rect, app: &App) {
    let text = app.t("footer.line");
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {text}"),
            Style::default().fg(th::ACCENT).bg(th::BG),
        ))),
        area,
    );
}

// --- operation indicator --------------------------------------------------

/// Rendered under the tabs when a worker is busy.
fn op_line(app: &App) -> Option<Line<'static>> {
    let (label, since) = app.op?;
    let spin = SPINNER[(app.tick as usize / 3) % SPINNER.len()];
    let progress = match label {
        "dump" => app.dumper.progress.as_ref().map(|p| (p.done, p.total)),
        "search" => app.search.progress,
        "analyze" | "compare" => app.analysis.progress,
        _ => None,
    };
    let elapsed = since.elapsed().as_secs();
    let mut spans = vec![Span::styled(
        format!(" {spin} {label} "),
        Style::default().fg(th::ORANGE).add_modifier(Modifier::BOLD),
    )];
    if let Some((done, total)) = progress.filter(|(_, t)| *t > 0) {
        let pct = done as f64 / total as f64;
        let bar_w = 24usize;
        let filled = (pct * bar_w as f64) as usize;
        let bar: String = format!(
            "[{}{}]",
            "#".repeat(filled),
            "-".repeat(bar_w - filled)
        );
        spans.push(Span::styled(
            format!(" {bar} {:>5.1}%", pct * 100.0),
            Style::default().fg(th::ACCENT),
        ));
        spans.push(Span::styled(
            format!(
                " {} / {}",
                crate::system::fmt_bytes(done),
                crate::system::fmt_bytes(total)
            ),
            th::dim(),
        ));
    }
    spans.push(Span::styled(format!(" {elapsed}s"), th::dim()));
    Some(Line::from(spans))
}

// --- toasts ---------------------------------------------------------------

fn toasts(f: &mut Frame, area: Rect, app: &mut App) {
    if app.toasts.is_empty() {
        return;
    }
    let width = area.width.saturating_sub(2).clamp(24, 64);

    // First pass: compute geometry with immutable borrows.
    let mut items: Vec<(usize, Rect, crate::journal::Level, String)> = Vec::new();
    let mut y = area.y + area.height;
    for (idx, toast) in app.toasts.iter().enumerate().rev().take(4) {
        let icon = match toast.level {
            crate::journal::Level::Error => "[x]",
            crate::journal::Level::Warn => "[!]",
            crate::journal::Level::Ok => "[+]",
            _ => "[i]",
        };
        let label_len = toast.text.chars().count() as u16 + 6;
        let w = width.min(label_len.max(24));
        let lines = toast.text.chars().count() as u16 / w.max(1) + 1;
        let h = lines + 2;
        y = y.saturating_sub(h + 1);
        if y <= area.y {
            break;
        }
        items.push((
            idx,
            Rect {
                x: area.x + area.width - w,
                y,
                width: w,
                height: h,
            },
            toast.level,
            format!(" {icon} {}", toast.text),
        ));
    }

    // Second pass: render + register click targets (click closes a toast).
    for (idx, rect, level, text) in items {
        let color = th::level_color(level);
        f.render_widget(Clear, rect);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(color))
            .style(Style::default().bg(th::PANEL_ALT));
        let inner = block.inner(rect);
        f.render_widget(block, rect);
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(text, Style::default().fg(th::TEXT))))
                .wrap(Wrap { trim: true }),
            inner,
        );
        app.register_click(rect, ClickAction::DismissToast(idx));
    }
}

// --- help overlay ---------------------------------------------------------

fn help_overlay(f: &mut Frame, area: Rect, app: &mut App) {
    let w = area.width.saturating_sub(8).clamp(40, 96);
    let h = area.height.saturating_sub(4).clamp(12, 32);
    let rect = centered(area, w, h);
    f.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(th::ACCENT))
        .style(Style::default().bg(th::PANEL))
        .title(Span::styled(
            format!(" {} ", app.t("help.title")),
            Style::default().fg(th::ACCENT).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let mut lines = Vec::new();
    for l in app.t("help.body").lines() {
        lines.push(Line::styled(l.to_string(), th::base()));
    }
    lines.push(Line::default());
    lines.push(Line::styled(
        app.t("help.close"),
        Style::default().fg(th::ORANGE),
    ));
    let scroll = app.help_scroll.min(lines.len().saturating_sub(1) as u16);
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        inner,
    );
    // Clicking anywhere on the overlay closes it.
    app.register_click(rect, ClickAction::CloseHelp);
}

// --- first-run language picker -------------------------------------------

fn picker(f: &mut Frame, app: &mut App) {
    let area = f.area();
    f.render_widget(Block::default().style(Style::default().bg(th::BG)), area);
    let w = 56u16;
    let h = 14u16;
    let rect = centered(area, w, h);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(th::ACCENT))
        .style(Style::default().bg(th::PANEL))
        .title(Span::styled(
            " + MEMFORGE ",
            Style::default().fg(th::ACCENT).add_modifier(Modifier::BOLD),
        ))
        .title_alignment(Alignment::Center);
    let inner = block.inner(rect);
    f.render_widget(block, rect);

    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(inner);

    f.render_widget(
        Paragraph::new(app.t("picker.title"))
            .style(Style::default().fg(th::TEXT).add_modifier(Modifier::BOLD))
            .alignment(Alignment::Center),
        rows[0],
    );
    f.render_widget(
        Paragraph::new(app.t("picker.hint"))
            .style(th::dim())
            .alignment(Alignment::Center),
        rows[1],
    );

    for (i, lang) in crate::config::Lang::ALL.iter().enumerate() {
        let selected = app.picker_sel == i;
        let label = format!(
            " {}  {} {} ",
            if selected { ">" } else { " " },
            lang.flag(),
            lang.native_name()
        );
        let style = if selected {
            Style::default()
                .fg(th::TEXT)
                .bg(th::SEL_BG)
                .add_modifier(Modifier::BOLD)
        } else if app.hovered(rows[2 + i]) {
            Style::default()
                .fg(th::TEXT)
                .bg(th::PANEL_ALT)
                .add_modifier(Modifier::BOLD)
        } else {
            th::dim()
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(label, style)))
                .alignment(Alignment::Center),
            rows[2 + i],
        );
        app.register_click(rows[2 + i], ClickAction::PickLang(i));
    }
    f.render_widget(
        Paragraph::new(app.t("picker.footer"))
            .style(Style::default().fg(th::ORANGE))
            .alignment(Alignment::Center),
        rows[5],
    );
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w,
        height: h,
    }
}

// --- shared widgets -------------------------------------------------------

/// A titled panel with the standard look.
pub fn panel(title: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(th::BORDER))
        .style(th::panel_style())
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(th::ACCENT)
                .add_modifier(Modifier::BOLD),
        ))
}

/// Render a row of clickable buttons inside `area` (height >= 1) and register
/// each one as a click target. Buttons light up under the mouse cursor.
/// Returns the x position after the last button.
pub fn button_row(
    f: &mut Frame,
    app: &mut App,
    area: Rect,
    items: &[(&str, ClickAction)],
) -> u16 {
    let mut x = area.x;
    let end = area.x + area.width;
    for (label, action) in items {
        let text = format!(" {} ", label);
        let w = text.chars().count() as u16;
        if x + w > end {
            break;
        }
        let rect = Rect {
            x,
            y: area.y,
            width: w,
            height: 1.min(area.height),
        };
        let style = if app.hovered(rect) {
            // Hover: invert - bright accent background, dark text.
            Style::default()
                .fg(th::BG)
                .bg(th::ACCENT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(th::ACCENT).bg(th::PANEL_ALT)
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(text, style))),
            rect,
        );
        app.register_click(rect, action.clone());
        x += w + 1; // one space between buttons
    }
    x
}

/// Horizontal usage gauge.
pub fn gauge(label: String, ratio: f64, color: ratatui::style::Color) -> Gauge<'static> {
    Gauge::default()
        .gauge_style(Style::default().fg(color).bg(th::PANEL_ALT))
        .label(Span::styled(label, Style::default().fg(th::TEXT)))
        .ratio(ratio.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, Screen};
    use crate::config::{Config, Lang};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    /// Render every screen, the help overlay and the language picker to make
    /// sure no layout code panics on a typical terminal size (and on a tiny
    /// one, to catch underflow bugs).
    #[test]
    fn all_screens_render() {
        for (w, h) in [(120u16, 40u16), (80, 24), (60, 18)] {
            let mut cfg = Config::default();
            cfg.lang = Some(Lang::En);
            let mut app = App::new(cfg);
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();

            for screen in Screen::ALL {
                app.screen = screen;
                terminal
                    .draw(|f| draw(f, &mut app))
                    .unwrap_or_else(|e| panic!("{w}x{h} {screen:?}: {e}"));
            }

            // Help overlay on top of a screen.
            app.show_help = true;
            terminal
                .draw(|f| draw(f, &mut app))
                .unwrap_or_else(|e| panic!("help {w}x{h}: {e}"));
            app.show_help = false;

            // First-run language picker.
            app.need_lang = true;
            terminal
                .draw(|f| draw(f, &mut app))
                .unwrap_or_else(|e| panic!("picker {w}x{h}: {e}"));
        }
    }

    /// Toasts and an active operation must not break the status bar.
    #[test]
    fn busy_state_renders() {
        let mut cfg = Config::default();
        cfg.lang = Some(Lang::Ru);
        let mut app = App::new(cfg);
        app.toast(crate::journal::Level::Error, "тестовая ошибка");
        app.op = Some(("dump", std::time::Instant::now()));
        app.dumper.progress = Some(crate::dumper::DumpProgress {
            done: 512,
            total: 2048,
            ..Default::default()
        });
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
    }

    /// Simulated mouse: after a frame is drawn, clicking a tab must switch
    /// screens, and clicking the language picker must select a language.
    #[test]
    fn mouse_clicks_switch_screens() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        let mut cfg = Config::default();
        cfg.lang = Some(Lang::En);
        let mut app = App::new(cfg);
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();

        assert!(!app.clicks.is_empty(), "frame registered no click targets");

        // Tab row: tabs start at x=1, y=2 on a 120x40 terminal.
        // " Dashboard " = 11 cols, "|", " Processes " = 11 cols, "|",
        // " Dumper " = 8 cols -> Dumper occupies x 25..32.
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 27,
            row: 2,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        app.on_mouse(click);
        assert_eq!(app.screen, Screen::Dumper);

        // Wheel on the Processes screen moves the selection.
        app.screen = Screen::Processes;
        app.proc_sel = 0;
        let wheel_down = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 10,
            row: 10,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        app.on_mouse(wheel_down);
        assert_eq!(app.proc_sel, 1);
    }

    /// The first-run picker reacts to clicks on the language rows.
    #[test]
    fn mouse_picks_language() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        let cfg = Config::default(); // lang = None -> picker
        let mut app = App::new(cfg);
        assert!(app.need_lang);
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();

        // Picker rows: centered block h=14 -> top = (30-14)/2 = 8;
        // +1 border, +2 title row, +1 hint row -> first language row at y=12.
        let row_y = 8 + 1 + 2 + 1;
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 50,
            row: row_y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        app.on_mouse(click);
        assert!(!app.need_lang, "clicking a language must close the picker");
        assert_eq!(app.lang, Lang::En);
    }
}
