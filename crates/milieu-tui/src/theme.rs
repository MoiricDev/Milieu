//! Single source of truth for the 10-token `DESIGN.md` TUI color palette.

use ratatui::style::{Color, Modifier, Style};

/// Active visual theme mode (`Obsidian` dark default, `WarmLight` paper alternate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Obsidian,
    WarmLight,
}

impl ThemeMode {
    #[must_use]
    pub fn toggle(self) -> Self {
        match self {
            Self::Obsidian => Self::WarmLight,
            Self::WarmLight => Self::Obsidian,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "obsidian",
            Self::WarmLight => "paper",
        }
    }
}

/// Exact 10 semantic color tokens from `DESIGN.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TuiTheme {
    pub mode: ThemeMode,
    pub bg_canvas: Color,
    pub bg_panel: Color,
    pub bg_elevated: Color,
    pub fg_primary: Color,
    pub fg_muted: Color,
    pub border_hairline: Color,
    pub accent_primary: Color,
    pub state_ok: Color,
    pub state_warn: Color,
    pub state_err: Color,
}

impl TuiTheme {
    /// Dark Obsidian palette (`[data-theme="dark"]`).
    #[must_use]
    pub const fn obsidian() -> Self {
        Self {
            mode: ThemeMode::Obsidian,
            bg_canvas: Color::Rgb(15, 16, 18),
            bg_panel: Color::Rgb(22, 24, 28),
            bg_elevated: Color::Rgb(30, 33, 39),
            fg_primary: Color::Rgb(230, 225, 216),
            fg_muted: Color::Rgb(148, 143, 134),
            border_hairline: Color::Rgb(42, 46, 54),
            accent_primary: Color::Rgb(232, 106, 36),
            state_ok: Color::Rgb(79, 168, 112),
            state_warn: Color::Rgb(217, 155, 38),
            state_err: Color::Rgb(217, 78, 78),
        }
    }

    /// Warm-Light Paper palette (`[data-theme="warm-light"]`).
    #[must_use]
    pub const fn warm_light() -> Self {
        Self {
            mode: ThemeMode::WarmLight,
            bg_canvas: Color::Rgb(244, 239, 230),
            bg_panel: Color::Rgb(235, 228, 216),
            bg_elevated: Color::Rgb(224, 215, 199),
            fg_primary: Color::Rgb(28, 26, 23),
            fg_muted: Color::Rgb(92, 87, 79),
            border_hairline: Color::Rgb(207, 198, 182),
            accent_primary: Color::Rgb(200, 79, 14),
            state_ok: Color::Rgb(38, 122, 70),
            state_warn: Color::Rgb(166, 111, 8),
            state_err: Color::Rgb(181, 43, 43),
        }
    }

    #[must_use]
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Obsidian => Self::obsidian(),
            ThemeMode::WarmLight => Self::warm_light(),
        }
    }

    #[must_use]
    pub fn canvas(&self) -> Style {
        Style::default().bg(self.bg_canvas).fg(self.fg_primary)
    }

    #[must_use]
    pub fn panel(&self) -> Style {
        Style::default().bg(self.bg_panel).fg(self.fg_primary)
    }

    #[must_use]
    pub fn elevated(&self) -> Style {
        Style::default().bg(self.bg_elevated).fg(self.fg_primary)
    }

    #[must_use]
    pub fn muted(&self, bg: Color) -> Style {
        Style::default().bg(bg).fg(self.fg_muted)
    }

    #[must_use]
    pub fn hairline(&self, bg: Color) -> Style {
        Style::default().bg(bg).fg(self.border_hairline)
    }

    #[must_use]
    pub fn fg(&self, color: Color, bg: Color) -> Style {
        Style::default().bg(bg).fg(color)
    }

    #[must_use]
    pub fn bold(&self, color: Color, bg: Color) -> Style {
        Style::default()
            .bg(bg)
            .fg(color)
            .add_modifier(Modifier::BOLD)
    }

    #[must_use]
    pub fn italic(&self, color: Color, bg: Color) -> Style {
        Style::default()
            .bg(bg)
            .fg(color)
            .add_modifier(Modifier::ITALIC)
    }

    #[must_use]
    pub fn accent_btn(&self) -> Style {
        Style::default()
            .bg(self.accent_primary)
            .fg(self.bg_canvas)
            .add_modifier(Modifier::BOLD)
    }
}
