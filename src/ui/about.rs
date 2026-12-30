//! About screen: authors, project info, stack and usage disclaimer.

use crate::app::App;
use crate::ui::{panel, theme as th};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let rows = Layout::vertical([
        Constraint::Length(10), // banner
        Constraint::Min(6),     // authors + info
        Constraint::Length(5),  // disclaimer
    ])
    .split(area);

    banner(f, rows[0], app);
    let cols = Layout::horizontal([
        Constraint::Percentage(50),
        Constraint::Percentage(50),
    ])
    .split(rows[1]);
    authors(f, cols[0], app);
    project(f, cols[1], app);
    disclaimer(f, rows[2], app);
}

fn banner(f: &mut Frame, area: Rect, app: &App) {
    // Figlet-style "MEMFORGE" built from per-letter columns so the word can
    // never come out garbled: M E M F O R G E.
    const M: &[&str; 6] = &[
        "███╗   ███╗",
        "████╗ ████║",
        "██╔████╔██║",
        "██║╚██╔╝██║",
        "██║ ╚═╝ ██║",
        "╚═╝     ╚═╝",
    ];
    const E: &[&str; 6] = &[
        "███████╗",
        "██╔════╝",
        "█████╗  ",
        "██╔══╝  ",
        "███████╗",
        "╚══════╝",
    ];
    const F: &[&str; 6] = &[
        "███████╗",
        "██╔════╝",
        "█████╗  ",
        "██╔══╝  ",
        "██║     ",
        "╚═╝     ",
    ];
    const O: &[&str; 6] = &[
        " ██████╗ ",
        "██╔═══██╗",
        "██║   ██║",
        "██║   ██║",
        "╚██████╔╝",
        " ╚═════╝ ",
    ];
    const R: &[&str; 6] = &[
        "██████╗ ",
        "██╔══██╗",
        "██████╔╝",
        "██╔══██╗",
        "██║  ██║",
        "╚═╝  ╚═╝",
    ];
    const G: &[&str; 6] = &[
        " ██████╗ ",
        "██╔════╝ ",
        "██║  ███╗",
        "██║   ██║",
        "╚██████╔╝",
        " ╚═════╝ ",
    ];
    const WORD: [&[&str; 6]; 8] = [M, E, M, F, O, R, G, E];

    let mut lines: Vec<Line> = (0..6)
        .map(|row| {
            let text: String = WORD.iter().map(|letter| letter[row]).collect();
            Line::styled(
                text,
                Style::default().fg(th::ACCENT).add_modifier(Modifier::BOLD),
            )
        })
        .collect();
    lines.push(Line::styled(
        format!(
            "  cross-platform memory dumper - v{} - {}",
            env!("CARGO_PKG_VERSION"),
            app.t("about.subtitle")
        ),
        th::dim(),
    ));
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("about.title"))),
        area,
    );
}

fn authors(f: &mut Frame, area: Rect, app: &App) {
    let lines = vec![
        Line::styled(
            format!("  {}", app.t("about.authors")),
            Style::default().fg(th::ACCENT).add_modifier(Modifier::BOLD),
        ),
        Line::default(),
        Line::from(vec![
            Span::styled("  DEV  ", Style::default().fg(th::CYAN)),
            Span::styled(
                format!("{}: ", app.t("about.developer")),
                th::dim(),
            ),
            Span::styled(
                "@uf0rs",
                Style::default().fg(th::GREEN).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("  TG   ", Style::default().fg(th::CYAN)),
            Span::styled(
                format!("{}: ", app.t("about.channel")),
                th::dim(),
            ),
            Span::styled(
                "@HSIIHprime",
                Style::default().fg(th::ORANGE).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("  WEB  ", Style::default().fg(th::CYAN)),
            Span::styled("uf0rs.studio", th::accent()),
        ]),
        Line::from(vec![
            Span::styled("  GIT  ", Style::default().fg(th::CYAN)),
            Span::styled("github.com/uf0rs", th::accent()),
        ]),
        Line::default(),
        Line::styled(format!("  {}", app.t("about.thanks")), th::dim()),
    ];
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("about.authors"))),
        area,
    );
}

fn project(f: &mut Frame, area: Rect, app: &App) {
    let lines = vec![
        Line::from(vec![
            Span::styled("  license  ", th::dim()),
            Span::styled("MIT", th::base()),
        ]),
        Line::from(vec![
            Span::styled("  stack    ", th::dim()),
            Span::styled("Rust - Ratatui - Crossterm - Serde - Clap", th::base()),
        ]),
        Line::from(vec![
            Span::styled("  formats  ", th::dim()),
            Span::styled("MFDP v1 (sha256-signed dumps)", th::base()),
        ]),
        Line::from(vec![
            Span::styled("  i18n     ", th::dim()),
            Span::styled("RU Russkiy - EN English - FR Francais", th::base()),
        ]),
        Line::from(vec![
            Span::styled("  os       ", th::dim()),
            Span::styled("windows - linux - macos", th::base()),
        ]),
        Line::default(),
        Line::styled(format!("  {}", app.t("about.dsl_note")), th::dim()),
        Line::styled(format!("  {}", app.t("about.dsl_note2")), th::dim()),
    ];
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("about.project"))),
        area,
    );
}

fn disclaimer(f: &mut Frame, area: Rect, app: &App) {
    let lines = vec![
        Line::styled(
            format!("  ! {}", app.t("about.disclaimer")),
            Style::default().fg(th::ORANGE),
        ),
        Line::styled(format!("   {}", app.t("about.disclaimer2")), th::dim()),
        Line::styled(format!("   {}", app.t("about.disclaimer3")), th::dim()),
    ];
    f.render_widget(
        Paragraph::new(lines).block(panel(&app.t("about.legal"))),
        area,
    );
}
