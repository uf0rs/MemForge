//! The DSL console: scrollback + input line.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let rows = Layout::vertical([
        Constraint::Min(4),
        Constraint::Length(3),
    ])
    .split(area);

    scrollback(f, rows[0], app);
    input_line(f, rows[1], app);

    // Clicking the input focuses it; clicking the scrollback unfocuses so the
    // Tab key can move on to the next screen.
    app.register_click(rows[1], crate::app::ClickAction::ConsoleFocus);
    app.register_click(rows[0], crate::app::ClickAction::ConsoleBlur);
}

fn scrollback(f: &mut Frame, area: Rect, app: &mut App) {
    let height = area.height.saturating_sub(2) as usize;
    let total = app.console.lines.len();

    // `scroll` counts lines up from the bottom; clamp it here.
    let max_scroll = total.saturating_sub(height);
    if app.console.scroll > max_scroll {
        app.console.scroll = max_scroll;
    }
    let end = total.saturating_sub(app.console.scroll);
    let start = end.saturating_sub(height);

    let mut lines: Vec<Line> = Vec::new();
    if total == 0 {
        lines.push(Line::styled(
            format!("  {}", app.t("console.welcome")),
            th::dim(),
        ));
        lines.push(Line::default());
        for ex in crate::dsl::examples() {
            lines.push(Line::from(vec![
                Span::styled("  try  ", Style::default().fg(th::GREEN)),
                Span::styled(*ex, th::accent()),
            ]));
        }
    } else {
        for l in &app.console.lines[start..end] {
            let style = if l.starts_with('>') {
                Style::default()
                    .fg(th::ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else if l.starts_with('!') {
                th::err()
            } else if l.starts_with('+') {
                th::ok()
            } else if l.starts_with("  ") {
                th::dim()
            } else {
                th::base()
            };
            lines.push(Line::styled(l.clone(), style));
        }
    }

    let scroll_hint = if app.console.scroll > 0 {
        format!(" ^{} ", app.console.scroll)
    } else {
        String::new()
    };
    let title = format!("{}{}", app.t("console.title"), scroll_hint);

    f.render_widget(Paragraph::new(lines).block(panel(&title)), area);
}

fn input_line(f: &mut Frame, area: Rect, app: &App) {
    let prompt = if app.console.editing {
        Span::styled(
            " memforge> ",
            Style::default()
                .fg(th::GREEN)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(" memforge  ", th::dim())
    };
    let cursor = if app.console.editing { "_" } else { "" };
    let input_style = if app.console.editing {
        Style::default().fg(th::TEXT)
    } else {
        th::dim()
    };
    let placeholder = if app.console.input.is_empty() && app.console.editing {
        Span::styled(
            format!("{}{}", app.t("console.placeholder"), cursor),
            th::dim(),
        )
    } else {
        Span::styled(format!("{}{cursor}", app.console.input), input_style)
    };

    let block = Block::default()
        .borders(ratatui::widgets::Borders::ALL)
        .border_style(Style::default().fg(if app.console.editing {
            th::BORDER_FOCUS
        } else {
            th::BORDER
        }))
        .style(th::panel_style());
    let inner = block.inner(area);
    f.render_widget(block, area);
    f.render_widget(
        Paragraph::new(Line::from(vec![prompt, placeholder])),
        inner,
    );
}
