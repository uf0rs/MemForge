//! Logs screen: live journal (left) and persisted operation history (right).

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let cols = Layout::horizontal([
        Constraint::Percentage(62),
        Constraint::Percentage(38),
    ])
    .split(area);
    journal(f, cols[0], app);
    history(f, cols[1], app);
}

fn journal(f: &mut Frame, area: Rect, app: &mut App) {
    let height = area.height.saturating_sub(2) as usize;
    let entries: Vec<_> = app.journal.entries().collect();
    let total = entries.len();

    // Keep the selection visible: select from the bottom when at the end.
    let sel = app.logs_sel.min(total.saturating_sub(1));

    let mut lines: Vec<Line> = Vec::new();
    let mut window_start = 0usize;
    if total == 0 {
        lines.push(Line::styled(
            format!("  {}", app.t("logs.empty")),
            th::dim(),
        ));
    } else {
        // Show the window ending at `total - sel`.
        let bottom = total - sel;
        let start = bottom.saturating_sub(height);
        window_start = start;
        for e in &entries[start..bottom] {
            let color = th::level_color(e.level);
            lines.push(Line::from(vec![
                Span::styled(format!("{} ", e.ts.format("%H:%M:%S")), th::dim()),
                Span::styled(
                    format!("{:<5} ", e.level.tag()),
                    Style::default().fg(color),
                ),
                Span::styled(
                    format!("[{}] ", e.source),
                    Style::default().fg(th::PURPLE),
                ),
                Span::styled(e.msg.clone(), th::base()),
            ]));
        }
    }

    let title = format!("{} ({})", app.t("logs.journal"), total);
    f.render_widget(Paragraph::new(lines).block(panel(&title)), area);

    // Clickable journal rows (borrow of `entries` has ended here).
    if total > 0 {
        let shown = height.min(total - window_start);
        for i in 0..shown {
            app.register_click(
                Rect {
                    x: area.x + 1,
                    y: area.y + 1 + i as u16,
                    width: area.width.saturating_sub(2),
                    height: 1,
                },
                crate::app::ClickAction::LogSel(window_start + i),
            );
        }
    }
}

fn history(f: &mut Frame, area: Rect, app: &App) {
    let mut lines: Vec<Line> = Vec::new();
    if app.history.is_empty() {
        lines.push(Line::styled(
            format!("  {}", app.t("logs.history_empty")),
            th::dim(),
        ));
    }
    for item in app.history.iter().rev().take(40) {
        let mark = if item.ok { "+" } else { "x" };
        let color = if item.ok { th::GREEN } else { th::RED };
        lines.push(Line::from(vec![
            Span::styled(format!(" {mark} "), Style::default().fg(color)),
            Span::styled(item.ts.format("%m-%d %H:%M").to_string(), th::dim()),
            Span::styled(
                format!(" {} ", item.action),
                Style::default().fg(th::ACCENT),
            ),
            Span::styled(
                item.details.chars().take(52).collect::<String>(),
                th::base(),
            ),
        ]));
    }
    let title = format!("{} ({})", app.t("logs.history"), app.history.len());
    f.render_widget(Paragraph::new(lines).block(panel(&title)), area);
}
