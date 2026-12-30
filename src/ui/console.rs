//! The DSL console: scrollback + input line, with a `/` completion popup.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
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

    // Drawn last so it sits on top and its rows win the hit-test.
    suggestions_popup(f, rows[0], rows[1], app);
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
        .borders(Borders::ALL)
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

/// Command list shown above the input line while the user is typing `/...`.
fn suggestions_popup(f: &mut Frame, above: Rect, input: Rect, app: &mut App) {
    if !app.console.editing {
        return;
    }
    let list = crate::dsl::completions(&app.console.input);
    if list.is_empty() || above.height < 3 {
        return;
    }

    let max_rows = 9usize;
    let rows = list.len().min(max_rows);
    let sel = app.console.suggest_sel.min(list.len() - 1);
    // Keep the selected row in view.
    let first = if sel >= rows { sel + 1 - rows } else { 0 };

    let height = (rows as u16 + 2).min(above.height);
    let rect = Rect {
        x: input.x,
        y: above.y + above.height - height,
        width: input.width,
        height,
    };

    let hint = app.t("console.suggest_hint");
    let title = format!(" / - {hint} ");
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(th::BORDER_FOCUS))
        .style(th::panel_style())
        .title(Span::styled(
            title,
            Style::default()
                .fg(th::ACCENT)
                .add_modifier(Modifier::BOLD),
        ));

    // Column layout: name, args, then the description if there is room.
    let name_w = list
        .iter()
        .map(|c| c.name.chars().count())
        .max()
        .unwrap_or(0);
    let args_w = list
        .iter()
        .map(|c| c.args.chars().count())
        .max()
        .unwrap_or(0);
    let prefix_w = 1 + name_w + 1 + args_w + 2;
    let show_desc = (rect.width as usize) > prefix_w + 16;

    let inner_w = rect.width.saturating_sub(2);
    let mut lines: Vec<Line> = Vec::new();
    let mut row_rects: Vec<Rect> = Vec::new();

    for (i, cmd) in list.iter().enumerate().skip(first).take(rows) {
        let is_sel = i == sel;
        let row_rect = Rect {
            x: rect.x + 1,
            y: rect.y + 1 + (i - first) as u16,
            width: inner_w,
            height: 1,
        };
        let hovered = app.hovered(row_rect);
        let highlight = is_sel || hovered;

        let mut spans: Vec<Span> = vec![
            Span::styled(
                format!(" {}", cmd.name),
                Style::default()
                    .fg(if highlight { th::BG } else { th::ACCENT })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {}", cmd.args),
                Style::default().fg(if highlight { th::BG } else { th::TEXT }),
            ),
        ];
        if show_desc {
            let used = 1 + cmd.name.chars().count() + 1 + cmd.args.chars().count();
            let pad = prefix_w.saturating_sub(used);
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(
                app.t(cmd.desc),
                Style::default().fg(if highlight { th::BG } else { th::DIM }),
            ));
        }
        let line = Line::from(spans);
        let line = if highlight {
            // Selected or hovered row: accent background, dark text.
            line.style(Style::default().bg(th::ACCENT))
        } else {
            line
        };
        lines.push(line);
        row_rects.push(row_rect);
    }

    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(lines).block(block), rect);

    for (n, r) in row_rects.into_iter().enumerate() {
        app.register_click(r, crate::app::ClickAction::ConsoleSuggest(first + n));
    }
}

#[cfg(test)]
mod tests {
    use crate::app::{App, ClickAction, Screen};
    use crate::config::{Config, Lang};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// Typing `/` opens the command list at every terminal size, the list is
    /// clickable, and Tab/Enter complete the selected command.
    #[test]
    fn slash_popup_renders_and_completes() {
        for (w, h) in [(120u16, 40u16), (80, 24), (60, 18)] {
            let mut cfg = Config::default();
            cfg.lang = Some(Lang::En);
            let mut app = App::new(cfg);
            app.screen = Screen::Console;
            app.console.editing = true;
            app.console.input = "/".into();
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal
                .draw(|f| crate::ui::draw(f, &mut app))
                .unwrap_or_else(|e| panic!("{w}x{h}: {e}"));
            assert!(
                app.clicks
                    .iter()
                    .any(|(_, a)| matches!(a, ClickAction::ConsoleSuggest(_))),
                "{w}x{h}: popup rows are not clickable"
            );
        }

        let mut cfg = Config::default();
        cfg.lang = Some(Lang::En);
        let mut app = App::new(cfg);
        app.screen = Screen::Console;
        app.console.editing = true;

        // Type `/gr` -> only `/grab` matches; Tab completes it with a space.
        app.on_key(key(KeyCode::Char('/')));
        app.on_key(key(KeyCode::Char('g')));
        app.on_key(key(KeyCode::Char('r')));
        assert_eq!(crate::dsl::completions(&app.console.input).len(), 1);
        app.on_key(key(KeyCode::Tab));
        assert_eq!(app.console.input, "/grab ");

        // With arguments typed the popup closes and Enter runs the command.
        app.console.input = "/help".into();
        app.console.editing = true;
        app.on_key(key(KeyCode::Enter));
        assert!(
            !app.console.lines.is_empty(),
            "Enter on an argument-less suggestion must run it"
        );
        assert_eq!(app.console.input, "");
    }
}
