use async_trait::async_trait;
use soteria_providers::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, StreamChunk,
};
use soteria_runtime::AgentSessionRuntime;
use soteria_security::trust::TrustMode;
use soteria_storage::StorageDb;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct RecordingProvider {
    endpoint: &'static str,
    requests: Mutex<Vec<(String, soteria_providers::Reasoning)>>,
}

#[async_trait]
impl ProviderAdapter for RecordingProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }
    fn model(&self) -> &str {
        "original"
    }
    fn endpoint(&self) -> Option<&str> {
        Some(self.endpoint)
    }
    async fn stream_chat(
        &self,
        request: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        _: CancellationToken,
    ) -> Result<(), ProviderError> {
        self.requests
            .lock()
            .unwrap()
            .push((request.model, request.reasoning));
        tx.send(StreamChunk::TextDelta("recorded".into()))
            .await
            .unwrap();
        Ok(())
    }
}

#[tokio::test]
async fn selection_reaches_requests_and_survives_reopen_without_crossing_routes() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let cwd = root.join("ws");
    let config = root.join("config");
    std::fs::create_dir_all(&cwd).unwrap();
    let provider = Arc::new(RecordingProvider {
        endpoint: "https://api.openai.com/v1",
        requests: Mutex::default(),
    });
    let sid = {
        let rt = AgentSessionRuntime::new(StorageDb::open_in_dir(&config).unwrap());
        let session = rt
            .create_session(&cwd, TrustMode::ReadOnly, Some(provider.clone()))
            .unwrap();
        session.select_model("o3").unwrap();
        session.configure_reasoning("medium", false).unwrap();
        session.configure_reasoning("session high", false).unwrap();
        assert!(session.configure_reasoning("xhigh", false).is_err());
        assert!(session.select_model("../bad").is_err());
        session.submit_user_turn("first turn").await.unwrap();
        session.session_id
    };
    let rt = AgentSessionRuntime::new(StorageDb::open_in_dir(&config).unwrap());
    let fresh = rt
        .create_session(&cwd, TrustMode::ReadOnly, Some(provider.clone()))
        .unwrap();
    assert_eq!(fresh.diagnostics().model.as_deref(), Some("o3"));
    fresh.submit_user_turn("fresh turn").await.unwrap();
    fresh.select_model("another").unwrap();
    assert_eq!(
        fresh.reasoning_capability(),
        soteria_providers::ReasoningCapability::Unavailable
    );
    let previous = rt.resume_session(&sid, Some(provider.clone())).unwrap();
    previous.submit_user_turn("restored turn").await.unwrap();
    assert_eq!(
        *provider.requests.lock().unwrap(),
        [
            ("o3".into(), soteria_providers::Reasoning::Effort("high")),
            ("o3".into(), soteria_providers::Reasoning::Effort("medium")),
            ("o3".into(), soteria_providers::Reasoning::Effort("high"))
        ]
    );
    let other = Arc::new(RecordingProvider {
        endpoint: "https://second.invalid/v1",
        requests: Mutex::default(),
    });
    let other_session = rt
        .create_session(&cwd, TrustMode::ReadOnly, Some(other))
        .unwrap();
    assert_eq!(
        other_session.diagnostics().model.as_deref(),
        Some("original")
    );
    drop((fresh, previous, other_session, rt));
    std::fs::remove_dir_all(root).unwrap();
}
