//! Analysis screen: dump forensics (entropy, strings, regions) and
//! side-by-side comparison of two dumps.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Gauge, Paragraph, Row, Table};
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &mut App) {
    let rows = Layout::vertical([
        Constraint::Length(7),   // inputs
        Constraint::Length(4),   // progress
        Constraint::Length(11),  // summary + compare
        Constraint::Min(5),      // regions / strings
    ])
    .split(area);

    inputs(f, rows[0], app);
    progress(f, rows[1], app);
    summary(f, rows[2], app);
    details(f, rows[3], app);
}

fn inputs(f: &mut Frame, area: Rect, app: &mut App) {
    let a_edit = app.analysis.field.is_on() && app.analysis.active == 0;
    let b_edit = app.analysis.field.is_on() && app.analysis.active != 0;
    let lines = vec![
        Line::from(vec![
            Span::styled("  A       ", th::dim()),
            Span::styled(
                format!("{}{}", app.analysis.path_a, if a_edit { "_" } else { "" }),
                if a_edit {
                    Style::default().fg(th::TEXT)
                } else {
                    th::accent()
                },
            ),
        ]),
        Line::from(vec![
            Span::styled("  B       ", th::dim()),
            Span::styled(
                format!("{}{}", app.analysis.path_b, if b_edit { "_" } else { "" }),
                if b_edit {
                    Style::default().fg(th::TEXT)
                } else {
                    th::base()
                },
            ),
        ]),
        Line::from(vec![
            Span::styled("  export  ", th::dim()),
            Span::styled(">", th::dim()),
        ]),
        Line::from(vec![
            Span::styled("  note    ", th::dim()),
            Span::styled(
                if app.analysis.note.is_empty() {
                    app.t("analysis.idle").to_string()
                } else {
                    app.analysis.note.clone()
                },
                th::dim(),
            ),
        ]),
    ];
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("analysis.title"))),
        area,
    );

    // Path fields are clickable (click = edit).
    app.register_click(
        Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: 1,
        },
        crate::app::ClickAction::AnalysisPathFocus(0),
    );
    app.register_click(
        Rect {
            x: area.x + 1,
            y: area.y + 2,
            width: area.width.saturating_sub(2),
            height: 1,
        },
        crate::app::ClickAction::AnalysisPathFocus(1),
    );

    // Action + export buttons on the "export" line.
    let btn_row = Rect {
        x: area.x + 11,
        y: area.y + 3,
        width: area.width.saturating_sub(12),
        height: 1,
    };
    crate::ui::button_row(
        f,
        app,
        btn_row,
        &[
            ("> Analyse", crate::app::ClickAction::AnalysisRun),
            ("Compare", crate::app::ClickAction::AnalysisCompare),
            ("Latest", crate::app::ClickAction::AnalysisLatest),
            ("Verify", crate::app::ClickAction::AnalysisVerify),
            ("1 json", crate::app::ClickAction::AnalysisExport("json")),
            ("2 csv", crate::app::ClickAction::AnalysisExport("csv")),
            ("3 md", crate::app::ClickAction::AnalysisExport("md")),
        ],
    );
}

fn progress(f: &mut Frame, area: Rect, app: &App) {
    let block = panel(&app.t("analysis.status"));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if let Some((done, total)) = app.analysis.progress {
        let ratio = if total > 0 {
            done as f64 / total as f64
        } else {
            0.0
        };
        f.render_widget(
            Gauge::default()
                .gauge_style(Style::default().fg(th::PURPLE).bg(th::PANEL_ALT))
                .label(Span::styled(
                    format!("{done} / {total} ({:.1}%)", ratio * 100.0),
                    Style::default().fg(th::TEXT),
                ))
                .ratio(ratio.clamp(0.0, 1.0)),
            inner,
        );
    } else {
        f.render_widget(
            Paragraph::new(Line::styled(
                app.t("analysis.progress_idle"),
                th::dim(),
            )),
            inner,
        );
    }
}

fn summary(f: &mut Frame, area: Rect, app: &App) {
    let cols = Layout::horizontal([
        Constraint::Percentage(58),
        Constraint::Percentage(42),
    ])
    .split(area);

    // Left: dump summary.
    let mut lines: Vec<Line> = Vec::new();
    match &app.analysis.result {
        Some(a) => {
            let footer = if a.footer_ok {
                Span::styled(" [verified]", Style::default().fg(th::GREEN))
            } else {
                Span::styled(" [MISMATCH]", Style::default().fg(th::RED))
            };
            lines.push(Line::from(vec![
                Span::styled(format!("  {} ", a.name), th::title()),
                Span::styled(format!("pid {}", a.pid), th::dim()),
                footer,
            ]));
            lines.push(Line::from(vec![
                Span::raw("  regions  "),
                Span::styled(a.region_count.to_string(), th::accent()),
                Span::raw("   size  "),
                Span::styled(crate::system::fmt_bytes(a.total_bytes), th::accent()),
                Span::raw("   date  "),
                Span::styled(
                    chrono::DateTime::from_timestamp(a.timestamp as i64, 0)
                        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_else(|| "-".into()),
                    th::dim(),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  sha256  "),
                Span::styled(
                    format!("{}...", a.sha256.chars().take(32).collect::<String>()),
                    th::dim(),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  strings  "),
                Span::styled(a.strings.len().to_string(), th::accent()),
                Span::raw("   unique bytes  "),
                Span::styled(
                    crate::analysis::used_byte_values(a).to_string(),
                    th::accent(),
                ),
            ]));
        }
        None => {
            lines.push(Line::styled(
                format!("  {}", app.t("analysis.no_result")),
                th::dim(),
            ));
        }
    }
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("analysis.dump"))),
        cols[0],
    );

    // Right: comparison summary or entropy gauge.
    let mut lines = Vec::new();
    if let Some(c) = &app.analysis.comparison {
        lines.push(Line::from(vec![
            Span::styled("  A ", th::dim()),
            Span::styled(truncate(&c.a, 34), th::base()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  B ", th::dim()),
            Span::styled(truncate(&c.b, 34), th::base()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  = ", Style::default().fg(th::GREEN)),
            Span::styled(format!("{} ", c.same), th::base()),
            Span::styled("~ ", Style::default().fg(th::ORANGE)),
            Span::styled(format!("{} ", c.modified), th::base()),
            Span::styled("< ", Style::default().fg(th::PURPLE)),
            Span::styled(format!("{} ", c.only_a), th::base()),
            Span::styled("> ", Style::default().fg(th::CYAN)),
            Span::styled(format!("{} ", c.only_b), th::base()),
        ]));
        lines.push(Line::from(vec![
            Span::raw("  changed  "),
            Span::styled(crate::system::fmt_bytes(c.changed_bytes), th::accent()),
        ]));
    } else if let Some(a) = &app.analysis.result {
        let ratio = (a.entropy / 8.0).clamp(0.0, 1.0);
        let color = if a.entropy > 7.0 {
            th::PURPLE
        } else if a.entropy > 5.0 {
            th::ACCENT
        } else {
            th::CYAN
        };
        let block = panel(&app.t("analysis.entropy"));
        let inner = block.inner(cols[1]);
        f.render_widget(block, cols[1]);
        f.render_widget(
            Gauge::default()
                .gauge_style(Style::default().fg(color).bg(th::PANEL_ALT))
                .label(Span::styled(
                    format!("{:.3} bits/byte", a.entropy),
                    Style::default().fg(th::TEXT),
                ))
                .ratio(ratio),
            inner,
        );
        return;
    } else {
        lines.push(Line::styled(
            format!("  {}", app.t("analysis.compare_hint")),
            th::dim(),
        ));
    }
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("analysis.compare"))),
        cols[1],
    );
}

fn details(f: &mut Frame, area: Rect, app: &mut App) {
    // Comparison table wins when present and non-empty.
    if let Some(c) = &app.analysis.comparison {
        let header = Row::new(vec![
            ratatui::widgets::Cell::from("ADDRESS"),
            ratatui::widgets::Cell::from(app.t("analysis.col_state")),
            ratatui::widgets::Cell::from("SIZE A"),
            ratatui::widgets::Cell::from("SIZE B"),
            ratatui::widgets::Cell::from("ENT d"),
        ])
        .style(th::header());
        let rows: Vec<Row> = c
            .deltas
            .iter()
            .filter(|d| d.state != crate::compare::DeltaState::Same)
            .take(60)
            .map(|d| {
                let color = match d.state {
                    crate::compare::DeltaState::Modified => th::ORANGE,
                    crate::compare::DeltaState::OnlyA => th::PURPLE,
                    crate::compare::DeltaState::OnlyB => th::CYAN,
                    crate::compare::DeltaState::Same => th::GREEN,
                };
                Row::new(vec![
                    ratatui::widgets::Cell::from(format!("{:#014x}", d.vaddr)),
                    ratatui::widgets::Cell::from(d.state.label())
                        .style(Style::default().fg(color)),
                    ratatui::widgets::Cell::from(
                        d.size_a
                            .map(crate::system::fmt_bytes)
                            .unwrap_or_else(|| "-".into()),
                    ),
                    ratatui::widgets::Cell::from(
                        d.size_b
                            .map(crate::system::fmt_bytes)
                            .unwrap_or_else(|| "-".into()),
                    ),
                    ratatui::widgets::Cell::from(format!("{:+.3}", d.entropy_delta)),
                ])
                .style(th::base())
            })
            .collect();
        if rows.is_empty() {
            f.render_widget(
                Paragraph::new(Line::styled(
                    format!("  {}", app.t("analysis.identical")),
                    th::dim(),
                ))
                .block(panel(&app.t("analysis.diff"))),
                area,
            );
        } else {
            let widths = [
                Constraint::Length(16),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(12),
            ];
            f.render_widget(
                Table::new(rows, widths)
                    .header(header)
                    .block(panel(&app.t("analysis.diff"))),
                area,
            );
        }
        return;
    }

    let Some(a) = &app.analysis.result else {
        f.render_widget(
            Paragraph::new(Line::styled(
                format!("  {}", app.t("analysis.no_result")),
                th::dim(),
            ))
            .block(panel(&app.t("analysis.regions"))),
            area,
        );
        return;
    };

    // Region table + strings side by side.
    let cols = Layout::horizontal([
        Constraint::Percentage(62),
        Constraint::Percentage(38),
    ])
    .split(area);

    let header = Row::new(vec![
        ratatui::widgets::Cell::from("#"),
        ratatui::widgets::Cell::from("ADDRESS"),
        ratatui::widgets::Cell::from("SIZE"),
        ratatui::widgets::Cell::from("PERM"),
        ratatui::widgets::Cell::from("ENTROPY"),
        ratatui::widgets::Cell::from("ZEROS"),
    ])
    .style(th::header());

    let sel = app.analysis.region_sel;
    let rows: Vec<Row> = a
        .regions
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let style = if i == sel {
                th::selected()
            } else {
                th::base()
            };
            Row::new(vec![
                ratatui::widgets::Cell::from(r.index.to_string()),
                ratatui::widgets::Cell::from(format!("{:#014x}", r.vaddr)),
                ratatui::widgets::Cell::from(crate::system::fmt_bytes(r.size)),
                ratatui::widgets::Cell::from(r.perms.clone()),
                ratatui::widgets::Cell::from(format!("{:.2}", r.entropy)),
                ratatui::widgets::Cell::from(format!("{:.0}%", r.zero_ratio * 100.0)),
            ])
            .style(style)
        })
        .take(60)
        .collect();

    let widths = [
        Constraint::Length(5),
        Constraint::Length(16),
        Constraint::Length(10),
        Constraint::Length(5),
        Constraint::Length(8),
        Constraint::Length(7),
    ];

    let mut state = ratatui::widgets::TableState::default();
    state.select(Some(sel.min(a.regions.len().saturating_sub(1))));

    f.render_stateful_widget(
        Table::new(rows, widths)
            .header(header)
            .block(panel(&app.t("analysis.regions"))),
        cols[0],
        &mut state,
    );

    // Strings pane.
    let mut lines = Vec::new();
    for s in a.strings.iter().take(20) {
        lines.push(Line::from(vec![
            Span::styled(format!(" {:#010x} ", s.offset), th::dim()),
            Span::styled(
                s.text.chars().take(46).collect::<String>(),
                th::base(),
            ),
        ]));
    }
    if lines.is_empty() {
        lines.push(Line::styled(
            format!("  {}", app.t("analysis.no_strings")),
            th::dim(),
        ));
    }
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("analysis.strings"))),
        cols[1],
    );

    // Clickable region rows (registered last so the `a` borrow has ended).
    let visible = (cols[0].height.saturating_sub(3)) as usize;
    for i in 0..visible.min(60) {
        app.register_click(
            Rect {
                x: cols[0].x + 1,
                y: cols[0].y + 2 + i as u16,
                width: cols[0].width.saturating_sub(2),
                height: 1,
            },
            crate::app::ClickAction::RegionSel(i),
        );
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(max).collect::<String>())
    }
}
