//! External Connectors registry: distinguishes available vs connected integrations,
//! tracks authentication state and capability boundaries (read vs write), and delegates lifecycle to McpManager.

use crate::mcp::{McpConnectionStatus, McpManager, McpServerConfig, StoredOAuthToken};
use crate::web_search::EXA_HOSTED_MCP_URL;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorAuthState {
    NotRequired,
    OAuthNeeded,
    TokenConfigured,
    Authenticated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorStatus {
    Available,
    Configured,
    Connected,
    NeedsAuth,
    Disabled,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorDescriptor {
    pub id: String,
    pub display_name: String,
    pub category: String,
    pub description: String,
    pub status: ConnectorStatus,
    pub auth_state: ConnectorAuthState,
    pub endpoint_or_command: String,
    pub read_tools: Vec<String>,
    pub write_tools: Vec<String>,
    pub unannotated_tools: Vec<String>,
    pub last_error: Option<String>,
}

struct CatalogTemplate {
    id: &'static str,
    display_name: &'static str,
    category: &'static str,
    description: &'static str,
    endpoint: &'static str,
    requires_auth: bool,
}

const BUILTIN_CONNECTOR_CATALOG: &[CatalogTemplate] = &[
    CatalogTemplate {
        id: "exa",
        display_name: "Exa Hosted Web Search",
        category: "Web & Research",
        description: "Built-in hosted Streamable HTTP MCP web search & page extraction (WebSearch / WebFetch).",
        endpoint: EXA_HOSTED_MCP_URL,
        requires_auth: false,
    },
    CatalogTemplate {
        id: "github",
        display_name: "GitHub MCP",
        category: "Code & VCS",
        description: "Issues, PRs, code search, and repository metadata via GitHub MCP endpoint.",
        endpoint: "https://api.githubcopilot.com/mcp/",
        requires_auth: true,
    },
    CatalogTemplate {
        id: "linear",
        display_name: "Linear",
        category: "Project Tracking",
        description: "Issues, cycles, and project updates via Linear hosted MCP.",
        endpoint: "https://mcp.linear.app/mcp",
        requires_auth: true,
    },
    CatalogTemplate {
        id: "notion",
        display_name: "Notion",
        category: "Knowledge Base",
        description: "Workspace pages and databases via Notion hosted MCP.",
        endpoint: "https://mcp.notion.com/mcp",
        requires_auth: true,
    },
    CatalogTemplate {
        id: "sentry",
        display_name: "Sentry",
        category: "Observability",
        description: "Error traces, releases, and issue triage via Sentry MCP.",
        endpoint: "https://mcp.sentry.dev/mcp",
        requires_auth: true,
    },
    CatalogTemplate {
        id: "figma",
        display_name: "Figma",
        category: "Design",
        description: "Design frames, tokens, and components via Figma MCP.",
        endpoint: "https://mcp.figma.com/mcp",
        requires_auth: true,
    },
];

#[derive(Clone)]
pub struct ConnectorRegistry {
    mcp: McpManager,
}

impl ConnectorRegistry {
    pub fn new(mcp: McpManager) -> Self {
        Self { mcp }
    }

    pub fn list(&self) -> Vec<ConnectorDescriptor> {
        let mut by_id: BTreeMap<String, ConnectorDescriptor> = BTreeMap::new();

        for tpl in BUILTIN_CONNECTOR_CATALOG {
            let built_in_connected = tpl.id == "exa";
            by_id.insert(
                tpl.id.to_string(),
                ConnectorDescriptor {
                    id: tpl.id.to_string(),
                    display_name: tpl.display_name.to_string(),
                    category: tpl.category.to_string(),
                    description: tpl.description.to_string(),
                    status: if built_in_connected {
                        ConnectorStatus::Connected
                    } else {
                        ConnectorStatus::Available
                    },
                    auth_state: if tpl.requires_auth {
                        ConnectorAuthState::OAuthNeeded
                    } else {
                        ConnectorAuthState::NotRequired
                    },
                    endpoint_or_command: tpl.endpoint.to_string(),
                    read_tools: if built_in_connected {
                        vec!["WebSearch".into(), "WebFetch".into()]
                    } else {
                        Vec::new()
                    },
                    write_tools: Vec::new(),
                    unannotated_tools: Vec::new(),
                    last_error: None,
                },
            );
        }

        for entry in self.mcp.list() {
            let mut read_tools = Vec::new();
            let mut write_tools = Vec::new();
            let mut unannotated_tools = Vec::new();
            for tool in &entry.tools {
                match tool.annotations.as_ref().and_then(|a| a.read_only_hint) {
                    Some(true) => read_tools.push(tool.name.clone()),
                    Some(false) => write_tools.push(tool.name.clone()),
                    None => unannotated_tools.push(tool.name.clone()),
                }
            }
            let status = match entry.status {
                McpConnectionStatus::Configured => ConnectorStatus::Configured,
                McpConnectionStatus::Connected => ConnectorStatus::Connected,
                McpConnectionStatus::NeedsAuth => ConnectorStatus::NeedsAuth,
                McpConnectionStatus::Disabled => ConnectorStatus::Disabled,
                McpConnectionStatus::Failed => ConnectorStatus::Failed,
            };
            let auth_state = match entry.status {
                McpConnectionStatus::NeedsAuth => ConnectorAuthState::OAuthNeeded,
                McpConnectionStatus::Connected
                    if entry.config.summary_label().starts_with("http") =>
                {
                    ConnectorAuthState::Authenticated
                }
                _ => ConnectorAuthState::NotRequired,
            };

            let template = BUILTIN_CONNECTOR_CATALOG
                .iter()
                .find(|t| t.id == entry.name);
            by_id.insert(
                entry.name.clone(),
                ConnectorDescriptor {
                    id: entry.name.clone(),
                    display_name: template
                        .map(|t| t.display_name.to_string())
                        .unwrap_or_else(|| entry.name.clone()),
                    category: template
                        .map(|t| t.category.to_string())
                        .unwrap_or_else(|| format!("MCP ({})", entry.source)),
                    description: template
                        .map(|t| t.description.to_string())
                        .unwrap_or_else(|| format!("Configured MCP connector ({})", entry.source)),
                    status,
                    auth_state,
                    endpoint_or_command: entry.config.summary_label(),
                    read_tools,
                    write_tools,
                    unannotated_tools,
                    last_error: entry.last_error,
                },
            );
        }

        by_id.into_values().collect()
    }

    pub async fn connect_catalog(
        &self,
        id: &str,
        bearer_token: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<ConnectorDescriptor, String> {
        let already_configured = self.mcp.list().iter().any(|e| e.name == id);
        if !already_configured {
            let tpl = BUILTIN_CONNECTOR_CATALOG
                .iter()
                .find(|t| t.id == id)
                .ok_or_else(|| format!("Unknown connector `{id}`."))?;
            self.mcp.add_user_server(
                tpl.id,
                McpServerConfig::Http {
                    url: tpl.endpoint.to_string(),
                    headers: HashMap::new(),
                    oauth: None,
                    disabled: false,
                },
            )?;
        }
        if let Some(tok) = bearer_token.filter(|s| !s.trim().is_empty()) {
            self.mcp.set_token(
                id,
                StoredOAuthToken {
                    access_token: tok.trim().to_string(),
                    token_type: Some("Bearer".into()),
                    refresh_token: None,
                    expires_at_unix: None,
                },
            );
        }
        if let Err(err) = self.mcp.connect(id, cancel).await {
            return Err(format!("Connector `{id}` failed: {err}"));
        }
        self.list()
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| format!("Connector `{id}` state unavailable"))
    }

    pub fn disconnect(&self, id: &str) -> Result<(), String> {
        self.mcp.revoke_token(id);
        let _ = self.mcp.set_disabled(id, true);
        Ok(())
    }
}
