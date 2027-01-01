//! Core domain types, versioned semantic events, themes, redaction, and shared invariants for Soteria.

pub mod agent_foundation;
pub mod brand;
pub mod events;
pub mod redaction;
pub mod theme;
pub mod ui_protocol;
pub mod workbench;

pub use brand::{APP_NAME, APP_TAGLINE, APP_VERSION, SPINNER_VERBS, TURN_COMPLETION_VERBS};
