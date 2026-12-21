//! Pure Ratatui + Crossterm presentation layer bound to Soteria themes and runtime snapshots.

pub mod app;
pub mod composer;
pub mod management;
pub mod markdown;
mod menu;
pub mod model_picker;
pub mod overlays;
mod provider_manager;
pub mod render;
pub mod terminal;
pub mod theme;
pub mod transcript;

pub use app::{
    ActiveTurnSpinner, AppStateSnapshot, FocusTarget, HitRegions, ModalState,
    ModelDiscoveryOutcome, RunTuiOptions, TranscriptItem, run_interactive_tui,
};
pub use composer::ComposerState;
pub use render::render_app;
pub use theme::RatatuiTheme;
pub use transcript::TranscriptHit;
