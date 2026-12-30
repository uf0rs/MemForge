//! Dumper screen: target, region filter, output path, progress, recent dumps.

use crate::app::App;
use crate::dumper::RegionFilter;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Gauge, Paragraph, Row, Table};
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let rows = Layout::vertical([
        Constraint::Length(7),  // setup
        Constraint::Length(6),  // progress
        Constraint::Min(5),     // recent dumps
    ])
    .split(area);

    setup_panel(f, rows[0], app);
    progress_panel(f, rows[1], app);
    recent_panel(f, rows[2], app);
}

fn setup_panel(f: &mut Frame, area: Rect, app: &mut App) {
    let target = match &app.target {
        Some(t) => Line::from(vec![
            Span::styled(format!("  {} ", t.name), th::title()),
            Span::styled(format!("pid {}", t.pid), th::dim()),
            Span::styled(
                format!("   {}", crate::system::fmt_bytes(t.mem)),
                th::accent(),
            ),
        ]),
        None => Line::styled(format!("  {}", app.t("dumper.no_target")), th::dim()),
    };

    // Region filter chips - each chip is clickable.
    let mut chips: Vec<Span> = vec![Span::styled("  filter  ", th::dim())];
    let mut chip_rects: Vec<(Rect, RegionFilter)> = Vec::new();
    let mut chip_x = area.x + 1 + 10; // border + "  filter  "
    for f_ in RegionFilter::ALL.iter() {
        let active = app.dumper.filter == *f_;
        let text = format!("{}{} ", if active { ">" } else { " " }, f_.label());
        let w = text.chars().count() as u16;
        let rect = Rect {
            x: chip_x,
            y: area.y + 2, // border + target line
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
        chips.push(Span::styled(text, style));
        chip_rects.push((rect, *f_));
        chip_x += w;
    }
    chips.push(Span::styled(
        format!("  ({})", app.t("dumper.filter_keys")),
        th::dim(),
    ));

    let editing = app.dumper.field.is_on();
    let cursor = if editing { "_" } else { "" };
    let path_style = if editing {
        Style::default().fg(th::TEXT)
    } else {
        th::base()
    };

    let lines = vec![
        target,
        Line::from(chips),
        Line::from(vec![
            Span::styled("  output  ", th::dim()),
            Span::styled(format!("{}{cursor}", app.dumper.out_path), path_style),
        ]),
        Line::from(vec![
            Span::styled("  chunk   ", th::dim()),
            Span::styled(format!("{} MiB", app.cfg.chunk_mb), th::base()),
            Span::styled(
                format!("   {}", app.t("dumper.edit_hint")),
                th::dim(),
            ),
        ]),
        Line::from(vec![
            Span::styled("  stats   ", th::dim()),
            Span::styled(
                format!(
                    "{} - {}",
                    app.t("dumper.stats"),
                    app.tf(
                        "dumper.stats_value",
                        &[
                            &app.dumper.recent.len().to_string(),
                            &crate::system::fmt_bytes(
                                app.dumper.recent.iter().map(|(_, s)| *s).sum()
                            ),
                        ]
                    )
                ),
                th::base(),
            ),
        ]),
    ];

    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("dumper.title"))),
        area,
    );

    // Register clickable chips and the output path line.
    for (rect, filter) in chip_rects {
        app.register_click(rect, crate::app::ClickAction::DumperFilter(filter));
    }
    app.register_click(
        Rect {
            x: area.x + 1,
            y: area.y + 3, // border + target + chips
            width: area.width.saturating_sub(2),
            height: 1,
        },
        crate::app::ClickAction::DumperPathFocus,
    );
}

fn progress_panel(f: &mut Frame, area: Rect, app: &mut App) {
    let (ratio, label, _note) = match (&app.dumper.progress, &app.op) {
        (Some(p), _) if p.total > 0 => {
            let ratio = p.done as f64 / p.total as f64;
            let label = format!(
                "{} / {}  ({:.1}%)",
                crate::system::fmt_bytes(p.done),
                crate::system::fmt_bytes(p.total),
                ratio * 100.0
            );
            (ratio, label, app.t("dumper.working"))
        }
        (None, Some((label, since))) => {
            let spin = ["-", "\\", "|", "/"][(app.tick as usize / 3) % 4];
            (
                0.0,
                format!(" {spin} {label}"),
                format!("{}s", since.elapsed().as_secs()),
            )
        }
        _ => {
            let last = app.dumper.last.as_ref();
            let text = match last {
                Some(s) => app.tf(
                    "dumper.last_ok",
                    &[
                        &s.regions.to_string(),
                        &crate::system::fmt_bytes(s.bytes),
                        &s.elapsed_ms.to_string(),
                    ],
                ),
                None => app.t("dumper.idle"),
            };
            (0.0, text, String::new())
        }
    };

    let gauge = Gauge::default()
        .gauge_style(Style::default().fg(th::GREEN).bg(th::PANEL_ALT))
        .label(Span::styled(label, Style::default().fg(th::TEXT)))
        .ratio(ratio.clamp(0.0, 1.0));

    let inner = Layout::vertical([Constraint::Length(3), Constraint::Length(1)]).split(
        area.inner(ratatui::layout::Margin {
            horizontal: 1,
            vertical: 1,
        }),
    );

    let block = panel(&app.t("dumper.progress"));
    f.render_widget(block, area);

    f.render_widget(gauge, inner[0]);

    // Action buttons - fully clickable, light up on hover.
    let run_label = if app.op.is_some() {
        "... busy"
    } else {
        "> Dump"
    };
    let verify_label = if app.dumper.verifying {
        "... check"
    } else {
        "Verify"
    };
    crate::ui::button_row(
        f,
        app,
        inner[1],
        &[
            (run_label, crate::app::ClickAction::DumperRun),
            (verify_label, crate::app::ClickAction::DumperVerify),
            ("Refresh", crate::app::ClickAction::DumperRefresh),
        ],
    );
}

fn recent_panel(f: &mut Frame, area: Rect, app: &App) {
    let header = Row::new(vec![
        ratatui::widgets::Cell::from(app.t("dumper.col_file")),
        ratatui::widgets::Cell::from(app.t("dumper.col_size")),
    ])
    .style(th::header());

    let rows: Vec<Row> = app
        .dumper
        .recent
        .iter()
        .take(30)
        .map(|(p, size)| {
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let style = if app
                .dumper
                .last
                .as_ref()
                .map(|l| l.path == *p)
                .unwrap_or(false)
            {
                Style::default().fg(th::GREEN).bg(th::PANEL)
            } else {
                th::base()
            };
            Row::new(vec![
                ratatui::widgets::Cell::from(name),
                ratatui::widgets::Cell::from(crate::system::fmt_bytes(*size)),
            ])
            .style(style)
        })
        .collect();

    let widths = [Constraint::Min(30), Constraint::Length(12)];
    f.render_widget(
        Table::new(rows, widths)
            .header(header)
            .block(panel(&app.t("dumper.recent"))),
        area,
    );
}
