//! Settings screen: language, dump directory, tunables - persisted live.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let cols = Layout::horizontal([
        Constraint::Percentage(64),
        Constraint::Percentage(36),
    ])
    .split(area);

    settings_list(f, cols[0], app);
    hotkeys(f, cols[1], app);
}

fn settings_list(f: &mut Frame, area: Rect, app: &mut App) {
    let rows: Vec<(String, String)> = vec![
        (
            app.t("settings.language"),
            format!("{} {}", app.lang.flag(), app.lang.native_name()),
        ),
        (app.t("settings.dump_dir"), app.cfg.dump_dir.clone()),
        (
            app.t("settings.chunk"),
            format!("{} MiB", app.cfg.chunk_mb),
        ),
        (
            app.t("settings.max_matches"),
            app.cfg.max_matches.to_string(),
        ),
        (app.t("settings.log_level"), app.cfg.log_level.clone()),
        (
            app.t("settings.animations"),
            if app.cfg.animations {
                app.t("settings.on")
            } else {
                app.t("settings.off")
            },
        ),
        (app.t("settings.reset"), app.t("settings.reset_hint")),
    ];

    let mut lines: Vec<Line> = Vec::new();
    for (i, (name, value)) in rows.iter().enumerate() {
        let selected = i == app.settings_sel;
        let prefix = if selected { "> " } else { "  " };
        let row_rect = Rect {
            x: area.x + 1,
            y: area.y + 1 + i as u16,
            width: area.width.saturating_sub(2),
            height: 1,
        };
        let style = if selected {
            Style::default()
                .fg(th::TEXT)
                .bg(th::SEL_BG)
                .add_modifier(Modifier::BOLD)
        } else if app.hovered(row_rect) {
            Style::default()
                .fg(th::TEXT)
                .bg(th::PANEL_ALT)
                .add_modifier(Modifier::BOLD)
        } else {
            th::base()
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{prefix}{name:<18}"), style),
            Span::styled(
                format!("  {value}"),
                if selected {
                    th::accent()
                } else if app.hovered(row_rect) {
                    Style::default().fg(th::ACCENT)
                } else {
                    th::dim()
                },
            ),
        ]));
    }
    lines.push(Line::default());
    lines.push(Line::styled(
        format!("  {}", app.t("settings.edit_hint")),
        th::dim(),
    ));
    lines.push(Line::styled(
        format!("  {}", app.t("settings.save_hint")),
        th::dim(),
    ));

    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("settings.title"))),
        area,
    );

    // Clickable rows: click selects, clicking the selected row again changes
    // the value (same as Enter / the mouse wheel).
    for i in 0..rows.len() {
        app.register_click(
            Rect {
                x: area.x + 1,
                y: area.y + 1 + i as u16,
                width: area.width.saturating_sub(2),
                height: 1,
            },
            crate::app::ClickAction::SettingsRow(i),
        );
    }
}

fn hotkeys(f: &mut Frame, area: Rect, app: &App) {
    let keys = [
        ("Tab / Back", app.t("keys.next")),
        ("F1 ... F9", app.t("keys.jump")),
        ("?", app.t("keys.help")),
        ("q", app.t("keys.quit")),
        ("Up / Down", app.t("keys.navigate")),
        ("Left / Right", app.t("keys.adjust")),
        ("e or /", app.t("keys.edit")),
        ("Enter", app.t("keys.run")),
        ("Esc", app.t("keys.stop_edit")),
        ("s", app.t("keys.save")),
    ];
    let mut lines: Vec<Line> = Vec::new();
    for (k, desc) in keys {
        lines.push(Line::from(vec![
            Span::styled(format!("  {k:<12}"), Style::default().fg(th::GREEN)),
            Span::styled(desc, th::base()),
        ]));
    }
    lines.push(Line::default());
    lines.push(Line::styled(
        app.t("settings.hotkeys_title"),
        Style::default().fg(th::ACCENT).add_modifier(Modifier::BOLD),
    ));
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("settings.hotkeys"))),
        area,
    );
}
