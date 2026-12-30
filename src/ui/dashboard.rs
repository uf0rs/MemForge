//! Dashboard: live system facts, memory gauges, quick stats, journal tail.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let cols = Layout::horizontal([
        Constraint::Percentage(46),
        Constraint::Percentage(54),
    ])
    .split(area);
    let left = Layout::vertical([
        Constraint::Length(14), // system facts
        Constraint::Min(4),     // target / regions
    ])
    .split(cols[0]);
    let right = Layout::vertical([
        Constraint::Length(5), // ram gauge
        Constraint::Length(5), // cpu gauge
        Constraint::Length(5), // swap gauge
        Constraint::Min(4),    // journal tail
    ])
    .split(cols[1]);

    system_panel(f, left[0], app);
    target_panel(f, left[1], app);
    memory_panel(f, right[0], app);
    cpu_panel(f, right[1], app);
    swap_panel(f, right[2], app);
    journal_tail(f, right[3], app);

    // Clicking a dashboard panel jumps to the matching screen.
    app.register_click(
        left[1],
        crate::app::ClickAction::Screen(crate::app::Screen::Processes),
    );
    app.register_click(
        right[3],
        crate::app::ClickAction::Screen(crate::app::Screen::Logs),
    );
}

fn system_panel(f: &mut Frame, area: Rect, app: &App) {
    let info = app.sys_info();
    let mut lines = vec![
        kv("os", &info.os),
        kv("kernel", &info.kernel),
        kv("host", &format!("{} ({})", info.host, info.arch)),
        kv("cpu", &format!("{} x {} cores", info.cpu, info.cores)),
        kv("uptime", &crate::system::fmt_uptime(info.uptime)),
    ];
    lines.push(Line::default());
    let rights = if app.elevated {
        Line::from(vec![
            Span::raw("  rights      "),
            Span::styled(
                app.t("dashboard.admin_yes"),
                Style::default().fg(th::GREEN).add_modifier(Modifier::BOLD),
            ),
        ])
    } else {
        Line::from(vec![
            Span::raw("  rights      "),
            Span::styled(app.t("dashboard.admin_no"), Style::default().fg(th::ORANGE)),
        ])
    };
    lines.push(rights);
    lines.push(Line::from(vec![
        Span::raw("  language    "),
        Span::styled(
            format!("{} {}", app.lang.flag(), app.lang.native_name()),
            th::accent(),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::raw("  dump dir    "),
        Span::styled(app.cfg.dump_dir.clone(), th::dim()),
    ]));
    lines.push(Line::from(vec![
        Span::raw("  journal     "),
        Span::styled(format!("{} entries", app.journal.len()), th::dim()),
    ]));

    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("dashboard.system"))),
        area,
    );
}

fn target_panel(f: &mut Frame, area: Rect, app: &App) {
    let mut lines = Vec::new();
    match &app.target {
        Some(t) => {
            lines.push(Line::from(vec![
                Span::styled(format!("  {} ", t.name), th::title()),
                Span::styled(format!("pid {}", t.pid), th::dim()),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  memory  "),
                Span::styled(crate::system::fmt_bytes(t.mem), th::accent()),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  cpu     "),
                Span::styled(format!("{:.1}%", t.cpu), th::accent()),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  user    "),
                Span::styled(t.user.clone(), th::base()),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  status  "),
                Span::styled(t.status.clone(), th::base()),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  exe     "),
                Span::styled(truncate(&t.exe, 60), th::dim()),
            ]));
        }
        None => {
            lines.push(Line::styled(
                format!("  {}", app.t("dashboard.no_target")),
                th::dim(),
            ));
            lines.push(Line::styled(
                format!("  {}", app.t("dashboard.pick_hint")),
                th::dim(),
            ));
        }
    }
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::raw("  regions  "),
        Span::styled(
            if app.regions_for.is_some() {
                format!(
                    "{} ({} readable)",
                    app.regions.len(),
                    app.regions.iter().filter(|r| r.readable).count()
                )
            } else {
                app.regions_note.clone()
            },
            th::accent(),
        ),
    ]));

    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("dashboard.target"))),
        area,
    );
}

fn memory_panel(f: &mut Frame, area: Rect, app: &App) {
    let info = app.sys_info();
    let used = info.total_ram.saturating_sub(info.avail_ram);
    let ratio = if info.total_ram > 0 {
        used as f64 / info.total_ram as f64
    } else {
        0.0
    };
    let color = if ratio > 0.9 {
        th::RED
    } else if ratio > 0.75 {
        th::ORANGE
    } else {
        th::GREEN
    };
    let label = format!(
        "{} / {} ({:.1}%)",
        crate::system::fmt_bytes(used),
        crate::system::fmt_bytes(info.total_ram),
        ratio * 100.0
    );
    f.render_widget(
        crate::ui::gauge(label, ratio, color).block(panel(&app.t("dashboard.ram"))),
        area,
    );
}

fn cpu_panel(f: &mut Frame, area: Rect, app: &App) {
    let info = app.sys_info();
    let ratio = (info.global_cpu as f64 / 100.0).clamp(0.0, 1.0);
    let color = if ratio > 0.9 {
        th::RED
    } else if ratio > 0.7 {
        th::ORANGE
    } else {
        th::CYAN
    };
    f.render_widget(
        crate::ui::gauge(
            format!("{:.1}% load", info.global_cpu),
            ratio,
            color,
        )
        .block(panel(&app.t("dashboard.cpu"))),
        area,
    );
}

fn swap_panel(f: &mut Frame, area: Rect, app: &App) {
    let info = app.sys_info();
    let ratio = if info.total_swap > 0 {
        info.used_swap as f64 / info.total_swap as f64
    } else {
        0.0
    };
    let label = format!(
        "{} / {}",
        crate::system::fmt_bytes(info.used_swap),
        crate::system::fmt_bytes(info.total_swap)
    );
    f.render_widget(
        crate::ui::gauge(label, ratio, th::PURPLE).block(panel(&app.t("dashboard.swap"))),
        area,
    );
}

fn journal_tail(f: &mut Frame, area: Rect, app: &App) {
    let mut lines: Vec<Line> = Vec::new();
    let entries: Vec<_> = app.journal.entries().rev().take(20).collect();
    for e in entries.into_iter().rev() {
        let color = th::level_color(e.level);
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", e.ts.format("%H:%M:%S")), th::dim()),
            Span::styled(
                format!("[{}] ", e.level.tag()),
                Style::default().fg(color),
            ),
            Span::styled(
                e.msg.chars().take(80).collect::<String>(),
                th::base(),
            ),
        ]));
    }
    if lines.is_empty() {
        lines.push(Line::styled(app.t("dashboard.journal_empty"), th::dim()));
    }
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("dashboard.journal"))),
        area,
    );
}

fn kv(key: &str, value: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("  {key:<11}"), th::dim()),
        Span::styled(value.to_string(), th::base()),
    ])
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(max).collect::<String>())
    }
}
