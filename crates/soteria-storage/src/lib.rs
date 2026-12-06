//! SQLite + FTS5 persistence, semantic event log replay, session store, and config storage.

pub fn crate_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn storage_crate_loads() {
        assert!(super::crate_ready());
    }
}
