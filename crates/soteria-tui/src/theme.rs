//! Ratatui theme palette mapping with full-canvas fill and NO_COLOR fallback.

use ratatui::style::{Color, Modifier, Style};
use soteria_core::theme::{
    SoteriaPaletteId, SoteriaThemeDefinition, builtin_palette, parse_hex_rgb,
};

#[derive(Debug, Clone)]
pub struct RatatuiTheme {
    pub id: SoteriaPaletteId,
    pub name: String,
    pub no_color: bool,
    pub bg: Color,
    pub surface: Color,
    pub selection: Color,
    pub border: Color,
    pub fg: Color,
    pub muted: Color,
    pub accent: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
}

fn hex_to_color(hex: &str, no_color: bool, fallback: Color) -> Color {
    if no_color {
        return Color::Reset;
    }
    match parse_hex_rgb(hex) {
        Some((r, g, b)) => Color::Rgb(r, g, b),
        None => fallback,
    }
}

impl RatatuiTheme {
    pub fn from_palette(id: SoteriaPaletteId, no_color: bool) -> Self {
        Self::from_definition(id, &builtin_palette(id), no_color)
    }

    pub fn from_definition(
        id: SoteriaPaletteId,
        def: &SoteriaThemeDefinition,
        no_color: bool,
    ) -> Self {
        Self {
            id,
            name: def.name.clone(),
            no_color,
            bg: hex_to_color(&def.colors.background, no_color, Color::Reset),
            surface: hex_to_color(&def.colors.surface, no_color, Color::Reset),
            selection: hex_to_color(&def.colors.selection, no_color, Color::DarkGray),
            border: hex_to_color(&def.colors.border, no_color, Color::Gray),
            fg: hex_to_color(&def.colors.foreground, no_color, Color::Reset),
            muted: hex_to_color(&def.colors.muted, no_color, Color::Gray),
            accent: hex_to_color(&def.colors.accent, no_color, Color::Cyan),
            success: hex_to_color(&def.colors.success, no_color, Color::Green),
            warning: hex_to_color(&def.colors.warning, no_color, Color::Yellow),
            error: hex_to_color(&def.colors.error, no_color, Color::Red),
        }
    }

    pub fn canvas_style(&self) -> Style {
        Style::default().bg(self.bg).fg(self.fg)
    }

    pub fn surface_style(&self) -> Style {
        Style::default().bg(self.surface).fg(self.fg)
    }

    pub fn selection_style(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default().bg(self.selection).fg(self.fg)
        }
    }

    pub fn muted_style(&self) -> Style {
        Style::default().bg(self.bg).fg(self.muted)
    }

    pub fn accent_bold(&self) -> Style {
        Style::default()
            .bg(self.bg)
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }
}
