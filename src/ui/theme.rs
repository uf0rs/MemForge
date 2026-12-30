//! Dark professional theme for the MemForge TUI.

use ratatui::style::{Color, Modifier, Style};

pub const BG: Color = Color::Rgb(10, 13, 17);
pub const PANEL: Color = Color::Rgb(20, 25, 32);
pub const PANEL_ALT: Color = Color::Rgb(26, 32, 40);
pub const BORDER: Color = Color::Rgb(45, 52, 61);
pub const BORDER_FOCUS: Color = Color::Rgb(88, 166, 255);
pub const TEXT: Color = Color::Rgb(205, 212, 220);
pub const DIM: Color = Color::Rgb(110, 118, 129);
pub const ACCENT: Color = Color::Rgb(88, 166, 255);
pub const GREEN: Color = Color::Rgb(63, 185, 80);
pub const ORANGE: Color = Color::Rgb(214, 158, 46);
pub const RED: Color = Color::Rgb(248, 81, 73);
pub const PURPLE: Color = Color::Rgb(163, 113, 247);
pub const CYAN: Color = Color::Rgb(57, 224, 224);
pub const SEL_BG: Color = Color::Rgb(38, 55, 74);

pub fn base() -> Style {
    Style::default().fg(TEXT).bg(BG)
}

pub fn dim() -> Style {
    Style::default().fg(DIM).bg(BG)
}

pub fn accent() -> Style {
    Style::default().fg(ACCENT).bg(BG)
}

pub fn title() -> Style {
    Style::default()
        .fg(ACCENT)
        .bg(BG)
        .add_modifier(Modifier::BOLD)
}

pub fn header() -> Style {
    Style::default()
        .fg(CYAN)
        .bg(PANEL_ALT)
        .add_modifier(Modifier::BOLD)
}

pub fn selected() -> Style {
    Style::default()
        .fg(TEXT)
        .bg(SEL_BG)
        .add_modifier(Modifier::BOLD)
}

pub fn ok() -> Style {
    Style::default().fg(GREEN).bg(BG)
}

pub fn err() -> Style {
    Style::default().fg(RED).bg(BG)
}

pub fn panel_style() -> Style {
    Style::default().bg(PANEL)
}

/// Color for a log level tag.
pub fn level_color(level: crate::journal::Level) -> Color {
    use crate::journal::Level;
    match level {
        Level::Debug => DIM,
        Level::Info => ACCENT,
        Level::Ok => GREEN,
        Level::Warn => ORANGE,
        Level::Error => RED,
    }
}
