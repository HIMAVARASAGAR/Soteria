//! Soteria terminal identity and turn status copy.

pub const APP_NAME: &str = "soteria";
pub const APP_TAGLINE: &str = "Software engineering & security workbench";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A turn can be conversational. Avoid implying files were touched or checks ran.
pub const SPINNER_VERBS: &[&str] = &[
    "Soteria is on it",
    "Following the thread",
    "Weighing the details",
    "Sorting the signals",
    "Mapping the next step",
    "Linking the clues",
    "Tracing the question",
    "Taking stock",
    "Fitting pieces together",
    "Working through the task",
    "Considering the options",
    "Reading the context",
];

/// Elapsed-time prefixes for successful turns only.
pub const TURN_COMPLETION_VERBS: &[&str] = &[
    "Soteria finished in",
    "Turn wrapped up in",
    "Response ready in",
    "Turn complete in",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_labels_fit_the_status_line() {
        let mut seen = std::collections::HashSet::new();
        for group in [SPINNER_VERBS, TURN_COMPLETION_VERBS] {
            assert!(!group.is_empty());
            for label in group {
                assert!((1..=25).contains(&label.len()));
                assert!(label.is_ascii() && !label.contains('\n'));
                assert!(seen.insert(label));
            }
        }
    }
}
