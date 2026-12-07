//! Pure Ratatui + Crossterm presentation layer bound to Soteria themes and runtime snapshots.

pub mod app;
mod model_picker;
pub mod overlays;
mod provider_manager;
pub mod render;
pub mod terminal;
pub mod theme;

pub use app::{
    AppStateSnapshot, FocusTarget, HitRegions, ModalState, RunTuiOptions, TranscriptItem,
    run_interactive_tui,
};
pub use render::render_app;
pub use theme::RatatuiTheme;
