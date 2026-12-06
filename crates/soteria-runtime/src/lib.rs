//! Authoritative AgentSessionRuntime, ExecutionScheduler, tools, compaction, tasks, and subagent orchestration.

pub fn crate_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn runtime_crate_loads() {
        assert!(super::crate_ready());
    }
}
