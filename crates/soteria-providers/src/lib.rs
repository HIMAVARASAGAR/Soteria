//! Normalized LLM provider adapters, SSE stream parsing, and explicit configuration validation.

pub fn crate_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn providers_crate_loads() {
        assert!(super::crate_ready());
    }
}
