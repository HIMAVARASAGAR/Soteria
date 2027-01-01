//! CP6 orchestration tests: monotonic subagent permission boundaries, depth/cycle guards,
//! Task DAG, worktree traversal guards & real git worktrees, skills budget, and MCP stdio JSON-RPC.

use soteria_runtime::{
    ActiveSkillRegistry, ExecutionScheduler, PermissionBoundary, SchedulerConfig, SkillDefinition,
    StdioMcpClient, SubagentOrchestrator, TaskStatus, TaskStore, create_worktree,
    discover_skills_in_dir, enforce_subagent_permission_boundary, expand_env_vars, remove_worktree,
    validate_worktree_slug,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct TempDirGuard(PathBuf);
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn cp6_subagent_enforces_monotonic_permissions_depth_limit_and_cycle_detection() {
    let parent = PermissionBoundary {
        allowed_tools: Some(vec!["Read".into(), "Glob".into(), "Edit".into()]),
        denied_tools: vec!["Bash".into(), "Edit".into()],
    };
    let req = vec!["Read".into(), "Bash".into(), "Write".into()];
    let eff = enforce_subagent_permission_boundary(Some(&parent), Some(&req));
    // Bash was denied by parent; Write was not in parent's allowlist => ONLY Read remains!
    assert_eq!(eff.allowed_tools, Some(vec!["Read".into()]));
    assert!(eff.denied_tools.contains(&"Bash".into()));

    let orch =
        SubagentOrchestrator::new(ExecutionScheduler::new(SchedulerConfig::default()), Some(2));
    // Exceeding depth limit (2) rejects cleanly.
    let err = orch
        .delegate(
            "reviewer",
            "audit",
            "/repo",
            "openai",
            &["a:/repo".into(), "b:/repo".into()],
            Some(&parent),
            None,
            CancellationToken::new(),
            |_, _, _, _| async { Ok(("ok".into(), vec![])) },
        )
        .await
        .unwrap_err();
    assert!(err.contains("depth limit"));

    // Cycle detection rejects cleanly.
    let cyc = orch
        .delegate(
            "reviewer",
            "audit",
            "/repo",
            "openai",
            &["reviewer:/repo".into()],
            Some(&parent),
            None,
            CancellationToken::new(),
            |_, _, _, _| async { Ok(("ok".into(), vec![])) },
        )
        .await
        .unwrap_err();
    assert!(cyc.contains("cycle"));
}

#[test]
fn cp6_tasks_worktrees_and_skills_enforce_dag_slug_and_budget_invariants() {
    // Task DAG
    let tasks = TaskStore::default();
    let t1 = tasks.create("Audit src", "Run SAST", None);
    let t2 = tasks.create("Patch bug", "Fix SQLi", None);
    tasks.add_dependency(&t1.id, &t2.id).unwrap();
    assert!(
        tasks.add_dependency(&t2.id, &t1.id).is_err(),
        "cycle rejected"
    );
    tasks
        .update_status(&t1.id, TaskStatus::Completed, None)
        .unwrap();
    let list = tasks.list();
    assert!(
        list.iter()
            .find(|t| t.id == t2.id)
            .unwrap()
            .blocked_by
            .is_empty()
    );

    // Worktree slug validation + live git worktree create/remove
    assert!(validate_worktree_slug("../escape").is_err());
    assert!(validate_worktree_slug("foo/./bar").is_err());
    assert!(validate_worktree_slug("feat/audit-v1").is_ok());

    let repo = TempDirGuard::new("soteria-cp6-git");
    assert!(
        Command::new("git")
            .args(["init"])
            .current_dir(&repo.0)
            .output()
            .unwrap()
            .status
            .success()
    );
    Command::new("git")
        .args(["config", "user.email", "ci@example.com"])
        .current_dir(&repo.0)
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "CI"])
        .current_dir(&repo.0)
        .output()
        .unwrap();
    std::fs::write(repo.0.join("README.md"), "# test\n").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo.0)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "init"])
        .current_dir(&repo.0)
        .output()
        .unwrap();

    let handle = create_worktree(&repo.0, "sec-fix").unwrap();
    assert!(handle.path.join("README.md").is_file());
    remove_worktree(&repo.0, &handle).unwrap();
    assert!(!handle.path.exists());

    // Skills discovery + token budget
    let skills_dir = repo.0.join("skills");
    std::fs::create_dir_all(skills_dir.join("sast")).unwrap();
    std::fs::write(
        skills_dir.join("sast/SKILL.md"),
        "description: SAST check\nUse SAST tools.",
    )
    .unwrap();
    let found = discover_skills_in_dir(&skills_dir);
    assert_eq!(found.len(), 1);
    let mut reg = ActiveSkillRegistry::with_budget(100);
    reg.activate(found[0].clone()).unwrap();
    assert!(
        reg.activate(SkillDefinition {
            name: "huge".into(),
            description: "too big".into(),
            content: "x".repeat(2000),
            tokens: 500,
            source_path: None,
        })
        .is_err()
    );
}

#[test]
fn cp6_mcp_environment_expansion_handles_values_defaults_and_missing_variables() {
    let mut env = HashMap::new();
    env.insert("API_TOKEN".into(), "tok-123".into());
    let (expanded, missing) =
        expand_env_vars("Bearer ${API_TOKEN} ${OPT:-fallback} ${MISSING}", &env);
    assert_eq!(expanded, "Bearer tok-123 fallback ${MISSING}");
    assert_eq!(missing, vec!["MISSING"]);
}

// The production stdio client deliberately requires an OS process sandbox. The
// current sandbox backends are Seatbelt (macOS) and Bubblewrap (Linux), so this
// end-to-end transport test runs only where that production sandbox is available.
#[cfg(not(target_os = "windows"))]
#[tokio::test]
async fn cp6_mcp_stdio_jsonrpc_roundtrip_uses_production_sandbox() {
    let py_script = r#"
import sys, json
for line in sys.stdin:
    req = json.loads(line)
    if req.get("method") == "tools/list":
        resp = {"jsonrpc":"2.0","id":req["id"],"result":{"tools":[{"name":"echo_tool","description":"Echo back"}]}}
        sys.stdout.write(json.dumps(resp) + "\\n")
        sys.stdout.flush()
"#;
    let ws = TempDirGuard::new("stdio-workspace");
    let mut client = StdioMcpClient::spawn(
        &ws.0,
        "python3",
        &["-c".into(), py_script.into()],
        &HashMap::new(),
    )
    .await
    .unwrap();
    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "echo_tool");
}

// Windows must fail closed until a supported process-sandbox backend exists;
// never make this test pass by launching an MCP child process unsandboxed.
#[cfg(target_os = "windows")]
#[tokio::test]
async fn cp6_mcp_stdio_spawn_rejects_missing_windows_sandbox() {
    let ws = TempDirGuard::new("stdio-workspace");
    let err = match StdioMcpClient::spawn(&ws.0, "python", &[], &HashMap::new()).await {
        Ok(_) => panic!("stdio MCP must not launch without a supported sandbox"),
        Err(err) => err,
    };
    assert!(
        err.contains("MCP sandbox unavailable: A supported process sandbox is required"),
        "unexpected sandbox error: {err}"
    );
}

#[tokio::test]
async fn cp6_orchestration_telemetry_dedup_and_ready_dag_tasks() {
    use soteria_runtime::SubagentRunOutput;

    let sched = ExecutionScheduler::new(SchedulerConfig::default());
    let orch = SubagentOrchestrator::new(sched, Some(3));
    let out1 = orch
        .delegate_with_telemetry(
            "researcher",
            "inspect auth module",
            "/ws",
            "openai",
            &[],
            None,
            None,
            true,
            CancellationToken::new(),
            |_id, _eff, _lin, _cancel| async {
                Ok(SubagentRunOutput {
                    summary: "checked auth.rs".into(),
                    evidence_refs: vec!["src/auth.rs".into()],
                    input_tokens: 450,
                    output_tokens: 120,
                    tool_calls: 4,
                    redundant_reads: 1,
                    failed_tools: 0,
                    retries: 0,
                    completion_verified: true,
                })
            },
        )
        .await
        .unwrap();
    assert_eq!(out1.telemetry.tool_calls, 4);
    assert!(out1.telemetry.completion_verified);

    // Identical cached work hits deduplication cleanly without re-running closure.
    let _out2 = orch
        .delegate_with_telemetry(
            "researcher",
            "inspect auth module",
            "/ws",
            "openai",
            &[],
            None,
            None,
            true,
            CancellationToken::new(),
            |_id, _eff, _lin, _cancel| async { panic!("should have deduplicated") },
        )
        .await
        .unwrap();

    let snap = orch.telemetry();
    assert_eq!(snap.total_runs, 1);
    assert_eq!(snap.succeeded_runs, 1);
    assert_eq!(snap.deduplicated_hits, 1);
    assert_eq!(snap.total_input_tokens, 450);
    assert_eq!(snap.total_redundant_reads, 1);

    // DAG ready_tasks returns only unblocked pending tasks until blocker finishes.
    let store = TaskStore::default();
    let t1 = store.create("Step 1", "First", None);
    let t2 = store.create("Step 2", "Depends on 1", None);
    store.add_dependency(&t1.id, &t2.id).unwrap();
    let ready_before = store.ready_tasks();
    assert_eq!(ready_before.len(), 1);
    assert_eq!(ready_before[0].id, t1.id);
    store
        .update_status(&t1.id, TaskStatus::Completed, None)
        .unwrap();
    let ready_after = store.ready_tasks();
    assert_eq!(ready_after.len(), 1);
    assert_eq!(ready_after[0].id, t2.id);
}

#[test]
fn phase6_tool_argument_validation_catches_typos_and_empty_computer_use_instruction() {
    use soteria_runtime::AgentSessionRuntime;
    use soteria_security::trust::TrustMode;
    use soteria_storage::StorageDb;

    let root = std::env::temp_dir().join(format!(
        "soteria-cp6-argval-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let db = StorageDb::open_in_dir(&root).unwrap();
    let rt = AgentSessionRuntime::new(db);
    let session = rt.create_session(&root, TrustMode::Trusted, None).unwrap();
    let specs = session.all_tool_specs();

    let typo_err = soteria_runtime::session::validate_tool_call_arguments(
        &specs,
        "ComputerUse",
        &serde_json::json!({"instinition": "press enter in Chrome"}),
    )
    .unwrap_err();
    assert!(
        typo_err.contains("did you mean `instruction`"),
        "expected instruction typo suggestion, got: {typo_err}"
    );

    let empty_err = soteria_runtime::session::validate_tool_call_arguments(
        &specs,
        "ComputerUse",
        &serde_json::json!({"instruction": "   "}),
    )
    .unwrap_err();
    assert!(
        empty_err.contains("cannot be empty"),
        "expected non-empty error, got: {empty_err}"
    );

    soteria_runtime::session::validate_tool_call_arguments(
        &specs,
        "ComputerUse",
        &serde_json::json!({
            "instruction": "Search Google for Soteria",
            "target_app": "agent-browser",
            "background": true
        }),
    )
    .expect("valid ComputerUse arguments accepted");
}
