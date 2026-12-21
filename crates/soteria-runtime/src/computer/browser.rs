//! Private WebKit window. No connection to a personal browser or its profile.
use super::{Preview, View};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use url::Url;

pub(super) fn destination(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|_| "Invalid browser URL")?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if raw.len() > 512
        || soteria_core::redaction::redact_secrets(raw) != raw
        || raw.chars().any(char::is_control)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none()
        || url.port() == Some(0)
        || !(local && matches!(url.scheme(), "http" | "https")
            || url.scheme() == "https"
                && soteria_security::ssrf::validate_public_http_url(raw, &Default::default())
                    .is_ok())
    {
        return Err("Use an explicit localhost or public HTTPS URL without credentials".into());
    }
    Ok(url)
}

pub(super) struct Browser {
    pub preview: Preview,
    pub origin: String,
}
impl Browser {
    pub async fn open(url: &Url, cancel: &CancellationToken) -> Result<Self, String> {
        let preview = Preview::launch(true, cancel).await?;
        let origin = url.origin().ascii_serialization();
        preview
            .call(json!({"type":"open","url":url.as_str()}))
            .await?;
        Ok(Self { preview, origin })
    }
    pub async fn evaluate(&self, mut request: Value) -> Result<Value, String> {
        request["origin"] = self.origin.clone().into();
        self.preview
            .call(json!({"type":"dom","request":request}))
            .await
    }
    pub async fn view(&self) -> Result<View, String> {
        serde_json::from_value(self.evaluate(json!({})).await?)
            .map_err(|e| format!("Invalid browser observation: {e}"))
    }
}
