//! Core domain types, versioned semantic events, themes, and shared invariants for Soteria.

pub const APP_NAME: &str = "soteria";
pub const APP_TAGLINE: &str = "Software engineering & security workbench";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_constants_match_identity() {
        assert_eq!(APP_NAME, "soteria");
        assert!(!APP_TAGLINE.is_empty());
    }
}
