use soteria_runtime::{AgentSessionRuntime, profiles};
use soteria_security::trust::TrustMode;
use soteria_storage::StorageDb;

#[test]
fn profiles_activate_edit_restore_and_remove_independently() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let cfg = root.join("config");
    let db = StorageDb::open_in_dir(&cfg).unwrap();
    let rt = AgentSessionRuntime::new(db.clone());
    let session = rt.create_session(&ws, TrustMode::ReadOnly, None).unwrap();
    let mut alpha = profiles::draft("custom").unwrap();
    alpha.name = "alpha".into();
    alpha.endpoint = "http://127.0.0.1:11434/v1".into();
    alpha.model = "first".into();
    profiles::save(&session, alpha.clone(), None).unwrap();
    session.select_model("custom-model").unwrap();
    let mut beta = profiles::draft("custom").unwrap();
    beta.name = "beta".into();
    beta.endpoint = alpha.endpoint.clone();
    beta.model = "second".into();
    profiles::save(&session, beta.clone(), None).unwrap();
    assert_eq!(session.diagnostics().model.as_deref(), Some("second"));
    profiles::select(&session, &alpha).unwrap();
    assert_eq!(session.diagnostics().model.as_deref(), Some("custom-model"));
    alpha.model = "edited".into();
    profiles::save(&session, alpha.clone(), None).unwrap();
    let mut broken = alpha.clone();
    broken.endpoint = "https://account:password@example.invalid".into();
    assert!(profiles::save(&session, broken, None).is_err());
    assert_eq!(db.profiles().unwrap().len(), 2);
    let second = rt.switch_conversation(&session, None).unwrap();
    profiles::select(&second, &beta).unwrap();
    let db2 = StorageDb::open_in_dir(&cfg).unwrap();
    let rt2 = AgentSessionRuntime::new(db2.clone());
    let adapter = profiles::saved_provider(&db2, &session.session_id)
        .unwrap()
        .unwrap();
    let resumed = rt2.resume_session(&session.session_id, adapter).unwrap();
    assert_eq!(resumed.diagnostics().model.as_deref(), Some("edited"));
    let fresh = rt2.switch_conversation(&resumed, None).unwrap();
    assert_eq!(fresh.diagnostics().model.as_deref(), Some("edited"));
    assert_eq!(
        db2.profile_assignment(&fresh.session_id).unwrap().flatten(),
        Some(alpha.id.clone())
    );
    profiles::remove(&resumed, &alpha).unwrap();
    assert!(resumed.diagnostics().model.is_none());
    assert!(matches!(
        profiles::saved_provider(&db2, &session.session_id),
        Ok(Some(None))
    ));
    assert_eq!(db2.profiles().unwrap(), [beta]);
    drop((resumed, rt2, db2, second, session, rt, db));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn profiles_save_trims_endpoint_and_model_and_rejects_control_chars_in_key() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let cfg = root.join("config");
    let db = StorageDb::open_in_dir(&cfg).unwrap();
    let rt = AgentSessionRuntime::new(db.clone());
    let session = rt.create_session(&ws, TrustMode::ReadOnly, None).unwrap();

    let mut p = profiles::draft("custom").unwrap();
    p.name = "  trimmed  ".into();
    p.endpoint = "  http://127.0.0.1:11434/v1  ".into();
    p.model = "  openai/gpt-oss-120b  ".into();
    profiles::save(&session, p.clone(), Some("   ")).unwrap();
    assert_eq!(
        session.diagnostics().model.as_deref(),
        Some("openai/gpt-oss-120b")
    );
    let saved = db.profiles().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "trimmed");
    assert_eq!(saved[0].endpoint, "http://127.0.0.1:11434/v1");
    assert_eq!(saved[0].model, "openai/gpt-oss-120b");
    assert_eq!(saved[0].credential, "none");

    assert!(profiles::save(&session, p, Some("sk\nbad")).is_err());

    drop((session, rt, db));
    std::fs::remove_dir_all(root).unwrap();
}
