//! Pure Ratatui + Crossterm presentation layer bound to Soteria themes and runtime snapshots.

pub mod app;
pub mod render;
pub mod terminal;
pub mod theme;

pub use app::{RunTuiOptions, run_interactive_tui};
pub use theme::RatatuiTheme;
