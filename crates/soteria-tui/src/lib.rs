//! Pure Ratatui + Crossterm presentation layer bound to Soteria themes and runtime snapshots.

pub fn crate_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn tui_crate_loads() {
        assert!(super::crate_ready());
    }
}
