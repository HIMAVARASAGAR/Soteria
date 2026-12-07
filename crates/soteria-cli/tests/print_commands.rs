use std::{fs, path::Path, process::Command};

#[test]
fn local_diagnostics_run_without_credentials_or_transcript_messages() {
    let root = std::env::temp_dir().join(format!("soteria-print-{}", std::process::id()));
    let ws = root.join("workspace");
    fs::create_dir_all(&ws).unwrap();
    let cfg = root.join("config");
    let run = |prompt: &str, resume: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_soteria"));
        cmd.env_clear()
            .env("HOME", &root)
            .args(["--config-dir"])
            .arg(&cfg)
            .args(["--cwd"])
            .arg(&ws);
        if let Some(id) = resume {
            cmd.args(["--resume", id]);
        }
        cmd.args(["--print", prompt]).output().unwrap()
    };
    let initial = run("/request-size", None);
    assert!(
        initial.status.success(),
        "{}",
        String::from_utf8_lossy(&initial.stderr)
    );
    let db = soteria_storage::StorageDb::open_in_dir(&cfg).unwrap();
    let record = db.list_recent_sessions(1).unwrap().pop().unwrap();
    assert!(db.load_messages(&record.id).unwrap().is_empty());
    db.append_message(&record.id, "fixture", "user", "private fixture text", None)
        .unwrap();
    for (command, heading) in [
        ("/request-size", "Estimated context load"),
        ("/context", "Context usage"),
    ] {
        let result = run(command, Some(&record.id));
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(
            result.status.success()
                && text.contains(heading)
                && text.contains("Conversation history")
        );
        assert!(!text.contains("private fixture text"));
    }
    for (command, detail) in [
        ("/not-registered", "Unknown command"),
        ("/context invalid", "takes no arguments"),
        ("/settings", "requires an interactive session"),
    ] {
        let result = run(command, Some(&record.id));
        assert!(
            !result.status.success() && String::from_utf8_lossy(&result.stderr).contains(detail)
        );
    }

    for (command, expected) in [
        ("/status", "Workspace:"),
        ("/cost", "Usage summary"),
        ("/version", "soteria "),
        ("/doctor", "Soteria Doctor"),
        ("/permissions", "Trust mode:"),
        ("/rename Incident Review", "Session renamed"),
        ("/tag sec-audit", "Session tagged"),
        ("/connectors", "Exa Hosted Web Search"),
        ("/mcp list", "No MCP servers"),
        ("/plugin list", "No plugins installed"),
        ("/hooks list", "No hooks registered"),
        ("/skills list", "No skills discovered"),
        ("/tasks list", "No session tasks"),
        ("/memory", "FTS5 Virtual Memory"),
        ("/agents", "Built-in orchestration"),
        ("/computer-use status", "Agent-S Computer Use"),
    ] {
        let result = run(command, Some(&record.id));
        let text = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && text.contains(expected),
            "{command} failed: stdout=`{text}` stderr=`{}`",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert_eq!(db.load_messages(&record.id).unwrap().len(), 1);
    drop(db);
    fs::remove_dir_all(Path::new(&root)).unwrap();
}
