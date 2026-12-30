//! Process explorer: filterable table + memory map of the selected target.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Row, Table};
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let rows = Layout::vertical([
        Constraint::Length(3), // filter + summary bar
        Constraint::Percentage(58),
        Constraint::Min(6), // memory map
    ])
    .split(area);

    filter_bar(f, rows[0], app);
    // The filter bar is a click target: clicking it focuses the filter box.
    app.register_click(rows[0], crate::app::ClickAction::FilterFocus);
    proc_table(f, rows[1], app);
    region_table(f, rows[2], app);
}

fn filter_bar(f: &mut Frame, area: Rect, app: &App) {
    let focus = if app.filter_editing {
        Style::default().fg(th::TEXT)
    } else {
        th::dim()
    };
    let cursor = if app.filter_editing { "_" } else { "" };
    let count = app.filtered_procs().len();
    let summary = format!(" {} / {} ", count, app.procs.len());
    let line = Line::from(vec![
        Span::styled(" filter ", th::accent()),
        Span::styled(format!("{}{cursor}", app.filter), focus),
        Span::raw("   "),
        Span::styled(app.t("processes.filter_hint"), th::dim()),
        Span::raw("     "),
        Span::styled(summary, th::accent()),
        match &app.target {
            Some(t) => Span::styled(
                format!("  target {}", t.pid),
                Style::default().fg(th::PURPLE),
            ),
            None => Span::raw(""),
        },
    ]);
    f.render_widget(
        ratatui::widgets::Paragraph::new(line).block(panel(&app.t("processes.title"))),
        area,
    );
}

fn proc_table(f: &mut Frame, area: Rect, app: &mut App) {
    let procs: Vec<_> = app.filtered_procs();
    let count = procs.len();
    let sel = app.proc_sel.min(count.saturating_sub(1));

    // Visible window geometry (mirrors ratatui's scroll behaviour):
    // block border (1) + header (1), data rows follow.
    let visible = (area.height.saturating_sub(3)) as usize;
    let offset = if sel >= visible && visible > 0 {
        sel + 1 - visible
    } else {
        0
    };
    let row_y0 = area.y + 2;

    // Which row (if any) sits under the mouse cursor?
    let hover_index = app.mouse.and_then(|(mx, my)| {
        if mx < area.x + 1 || mx >= area.x + area.width.saturating_sub(1) || my < row_y0 {
            return None;
        }
        let i = (my - row_y0) as usize;
        if i >= visible {
            None
        } else {
            Some(offset + i).filter(|abs| *abs < count)
        }
    });

    let header = Row::new(vec![
        Cell::from("PID"),
        Cell::from(app.t("processes.col_name")),
        Cell::from(app.t("processes.col_mem")),
        Cell::from("CPU%"),
        Cell::from(app.t("processes.col_user")),
        Cell::from(app.t("processes.col_status")),
        Cell::from(app.t("processes.col_path")),
    ])
    .style(th::header())
    .height(1);

    let selected_pid = app.target.as_ref().map(|t| t.pid);
    let table_rows: Vec<Row> = procs
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let style = if i == sel {
                th::selected()
            } else if Some(i) == hover_index {
                // Hover: lift the row out of the background.
                Style::default().fg(th::TEXT).bg(th::PANEL_ALT)
            } else if Some(p.pid) == selected_pid {
                Style::default().fg(th::PURPLE).bg(th::PANEL)
            } else if p.pid == std::process::id() {
                Style::default().fg(th::CYAN).bg(th::PANEL)
            } else {
                th::base()
            };
            Row::new(vec![
                Cell::from(p.pid.to_string()),
                Cell::from(p.name.chars().take(26).collect::<String>()),
                Cell::from(crate::system::fmt_bytes(p.mem)),
                Cell::from(format!("{:.1}", p.cpu)),
                Cell::from(p.user.chars().take(14).collect::<String>()),
                Cell::from(p.status.chars().take(10).collect::<String>()),
                Cell::from(p.exe.chars().take(70).collect::<String>()),
            ])
            .style(style)
        })
        .collect();

    let widths = [
        Constraint::Length(7),
        Constraint::Length(26),
        Constraint::Length(10),
        Constraint::Length(6),
        Constraint::Length(14),
        Constraint::Length(10),
        Constraint::Min(20),
    ];

    let mut state = ratatui::widgets::TableState::default();
    if count > 0 {
        state.select(Some(sel));
    }

    let mut row_rects: Vec<(usize, Rect)> = Vec::new();
    if visible > 0 {
        for i in 0..visible.min(count.saturating_sub(offset)) {
            row_rects.push((
                offset + i,
                Rect {
                    x: area.x + 1,
                    y: row_y0 + i as u16,
                    width: area.width.saturating_sub(2),
                    height: 1,
                },
            ));
        }
    }

    f.render_stateful_widget(
        Table::new(table_rows, widths)
            .header(header)
            .block(panel(&app.t("processes.list")))
            .row_highlight_style(th::selected())
            .highlight_symbol("> "),
        area,
        &mut state,
    );

    // Single click selects, double click takes the process as target.
    for (abs, rect) in row_rects {
        app.register_click(rect, crate::app::ClickAction::Proc(abs));
    }
}

fn region_table(f: &mut Frame, area: Rect, app: &App) {
    let mut lines: Vec<Line> = Vec::new();
    let title = match app.regions_for {
        Some(pid) => app.tf("processes.map_title", &[&pid.to_string(), &app.regions_note]),
        None => app.t("processes.map_none"),
    };

    if app.regions.is_empty() {
        lines.push(Line::styled(
            format!("  {}", app.t("processes.map_empty")),
            th::dim(),
        ));
    } else {
        lines.push(Line::from(vec![
            Span::styled(format!("  {:>16}", "BASE"), th::header()),
            Span::styled(format!(" {:>9}", "SIZE"), th::header()),
            Span::styled(format!(" {:<5}", "PERM"), th::header()),
            Span::styled(format!(" {:<8}", "KIND"), th::header()),
            Span::styled(" LABEL", th::header()),
        ]));
        for r in app.regions.iter().filter(|r| r.readable).take(40) {
            lines.push(Line::from(vec![
                Span::styled(format!("  {:#016x}", r.base), th::accent()),
                Span::styled(
                    format!(" {:>9}", crate::system::fmt_bytes(r.size)),
                    th::base(),
                ),
                Span::styled(
                    format!(" {:<5}", r.perms()),
                    Style::default().fg(if r.executable { th::GREEN } else { th::TEXT }),
                ),
                Span::styled(format!(" {:<8}", r.kind), th::dim()),
                Span::styled(format!(" {}", truncate(&r.label, 48)), th::dim()),
            ]));
        }
        let total: u64 = app
            .regions
            .iter()
            .filter(|r| r.readable)
            .map(|r| r.size)
            .sum();
        lines.push(Line::styled(
            format!(
                "  ... {} readable, {} total",
                app.regions.iter().filter(|r| r.readable).count(),
                crate::system::fmt_bytes(total)
            ),
            th::dim(),
        ));
    }

    f.render_widget(
        ratatui::widgets::Paragraph::new(lines).block(panel(&title)),
        area,
    );
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(max).collect::<String>())
    }
}
