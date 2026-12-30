//! Search screen: pattern hunt over live memory, dumps or raw files.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Gauge, Paragraph, Row, Table};
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let rows = Layout::vertical([
        Constraint::Length(7), // inputs
        Constraint::Length(4), // progress / note
        Constraint::Min(5),    // results
    ])
    .split(area);

    inputs(f, rows[0], app);
    progress(f, rows[1], app);
    results(f, rows[2], app);
}

fn inputs(f: &mut Frame, area: Rect, app: &mut App) {
    let scope_labels = [
        app.t("search.scope_live"),
        app.t("search.scope_dump"),
        app.t("search.scope_raw"),
    ];
    let mut scope_line = vec![Span::styled("  scope   ", th::dim())];
    let mut scope_rects: Vec<(Rect, u8)> = Vec::new();
    let mut chip_x = area.x + 1 + 10; // border + "  scope   "
    for (i, label) in scope_labels.iter().enumerate() {
        let active = app.search.scope as usize == i;
        let text = format!("[{}] {} ", if active { "*" } else { " " }, label);
        let w = text.chars().count() as u16;
        let rect = Rect {
            x: chip_x,
            y: area.y + 1,
            width: w,
            height: 1,
        };
        let style = if active {
            Style::default().fg(th::GREEN).add_modifier(Modifier::BOLD)
        } else if app.hovered(rect) {
            Style::default()
                .fg(th::TEXT)
                .bg(th::SEL_BG)
                .add_modifier(Modifier::BOLD)
        } else {
            th::dim()
        };
        scope_line.push(Span::styled(text, style));
        scope_rects.push((rect, i as u8));
        chip_x += w;
    }
    scope_line.push(Span::styled(
        format!("  ({})", app.t("search.scope_key")),
        th::dim(),
    ));

    let pat_edit = app.search.field.is_on() && app.search.active == 0;
    let tgt_edit = app.search.field.is_on() && app.search.active != 0;

    let lines = vec![
        Line::from(scope_line),
        Line::from(vec![
            Span::styled("  pattern ", th::dim()),
            Span::styled(
                format!(
                    "{}{}",
                    app.search.pattern,
                    if pat_edit { "_" } else { "" }
                ),
                if pat_edit {
                    Style::default().fg(th::TEXT)
                } else {
                    th::accent()
                },
            ),
        ]),
        Line::from(vec![
            Span::styled("  target  ", th::dim()),
            Span::styled(
                format!(
                    "{}{}",
                    if app.search.target.is_empty() {
                        app.t("search.target_default").to_string()
                    } else {
                        app.search.target.clone()
                    },
                    if tgt_edit { "_" } else { "" }
                ),
                if tgt_edit {
                    Style::default().fg(th::TEXT)
                } else {
                    th::base()
                },
            ),
        ]),
        Line::from(vec![
            Span::styled("  syntax  ", th::dim()),
            Span::styled("48 8B ?? 40 / 488B??40 / \"ascii string\"", th::dim()),
        ]),
        Line::from(vec![
            Span::styled("  hits    ", th::dim()),
            Span::styled(
                format!("{}", app.search.hits.len()),
                Style::default().fg(th::GREEN).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ({})", app.t("search.edit_hint")),
                th::dim(),
            ),
        ]),
    ];

    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("search.title"))),
        area,
    );

    // Click targets: scope chips, pattern and target fields.
    for (rect, scope) in scope_rects {
        app.register_click(rect, crate::app::ClickAction::SearchScope(scope));
    }
    app.register_click(
        Rect {
            x: area.x + 1,
            y: area.y + 2,
            width: area.width.saturating_sub(2),
            height: 1,
        },
        crate::app::ClickAction::SearchPatternFocus,
    );
    app.register_click(
        Rect {
            x: area.x + 1,
            y: area.y + 3,
            width: area.width.saturating_sub(2),
            height: 1,
        },
        crate::app::ClickAction::SearchTargetFocus,
    );
}

fn progress(f: &mut Frame, area: Rect, app: &mut App) {
    let block = panel(&app.t("search.status"));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let rows = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).split(inner);

    if let Some((done, total)) = app.search.progress {
        let ratio = if total > 0 {
            done as f64 / total as f64
        } else {
            0.0
        };
        f.render_widget(
            Gauge::default()
                .gauge_style(Style::default().fg(th::ACCENT).bg(th::PANEL_ALT))
                .label(Span::styled(
                    format!(
                        "{} / {} ({:.1}%)",
                        crate::system::fmt_bytes(done),
                        crate::system::fmt_bytes(total),
                        ratio * 100.0
                    ),
                    Style::default().fg(th::TEXT),
                ))
                .ratio(ratio.clamp(0.0, 1.0)),
            rows[0],
        );
    } else {
        let note = if app.search.note.is_empty() {
            app.t("search.idle")
        } else {
            app.search.note.clone()
        };
        f.render_widget(Paragraph::new(Line::styled(note, th::dim())), rows[0]);
    }

    crate::ui::button_row(
        f,
        app,
        rows[1],
        &[
            ("> Hunt", crate::app::ClickAction::SearchRun),
            ("1 json", crate::app::ClickAction::SearchExport("json")),
            ("2 csv", crate::app::ClickAction::SearchExport("csv")),
            ("clear", crate::app::ClickAction::SearchClear),
        ],
    );
}

fn results(f: &mut Frame, area: Rect, app: &App) {
    let header = Row::new(vec![
        ratatui::widgets::Cell::from("ADDRESS"),
        ratatui::widgets::Cell::from("HEX"),
        ratatui::widgets::Cell::from("ASCII"),
    ])
    .style(th::header());

    let height = area.height.saturating_sub(3) as usize;
    let start = app
        .search
        .scroll
        .min(app.search.hits.len().saturating_sub(1));

    let rows: Vec<Row> = app
        .search
        .hits
        .iter()
        .skip(start)
        .take(height.max(1))
        .map(|h| {
            let (hex, ascii) = crate::search::hit_preview(h);
            Row::new(vec![
                ratatui::widgets::Cell::from(format!("{:#014x}", h.address)),
                ratatui::widgets::Cell::from(hex),
                ratatui::widgets::Cell::from(ascii),
            ])
            .style(th::base())
        })
        .collect();

    let widths = [
        Constraint::Length(16),
        Constraint::Percentage(55),
        Constraint::Percentage(45),
    ];

    if app.search.hits.is_empty() {
        let msg = Line::styled(format!("  {}", app.t("search.empty")), th::dim());
        f.render_widget(
            Paragraph::new(msg).block(panel(&app.t("search.results"))),
            area,
        );
    } else {
        let title = format!(
            "{} - {}",
            app.t("search.results"),
            app.search.hits.len()
        );
        f.render_widget(
            Table::new(rows, widths)
                .header(header)
                .block(panel(&title)),
            area,
        );
    }
}
