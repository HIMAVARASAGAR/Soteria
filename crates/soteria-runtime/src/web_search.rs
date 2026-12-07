//! Native, provider-independent Web Search & Web Fetch tools backed by Exa's hosted MCP service
//! (`https://mcp.exa.ai/mcp`) over Streamable HTTP MCP.

use crate::mcp::{McpErrorKind, StreamableHttpMcpClient};
use crate::tools::{RuntimeTool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{Value, json};
use soteria_core::redaction::{redact_secrets, sanitize_terminal_text};
use soteria_security::ssrf::{
    SsrfValidationOptions, validate_public_http_url, validate_public_http_url_with_dns,
};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const EXA_HOSTED_MCP_URL: &str = "https://mcp.exa.ai/mcp";
const MAX_WEB_SEARCH_OUTPUT_BYTES: usize = 12 * 1024;
const MAX_WEB_FETCH_OUTPUT_BYTES: usize = 12 * 1024;

fn exa_endpoint_and_headers() -> (String, HashMap<String, String>) {
    let url = std::env::var("EXA_MCP_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| EXA_HOSTED_MCP_URL.to_string());
    let mut headers = HashMap::new();
    if let Ok(key) = std::env::var("EXA_API_KEY")
        && !key.trim().is_empty()
    {
        headers.insert("x-api-key".into(), key.trim().to_string());
    }
    (url, headers)
}

fn bound_utf8(raw: &str, max_bytes: usize) -> String {
    if raw.len() <= max_bytes {
        return raw.to_string();
    }
    let cut = raw.floor_char_boundary(max_bytes);
    format!(
        "{}\n... [web content truncated at {max_bytes} bytes]",
        &raw[..cut]
    )
}

fn host_matches_domain(url_str: &str, domain: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url_str) else {
        return false;
    };
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    let d = domain.trim().to_ascii_lowercase();
    host == d || host.ends_with(&format!(".{d}"))
}

fn filter_exa_blocks(
    raw: &str,
    allowed_domains: &[String],
    blocked_domains: &[String],
) -> (String, Vec<String>) {
    let mut urls = Vec::new();
    if allowed_domains.is_empty() && blocked_domains.is_empty() {
        for line in raw.lines() {
            if let Some(u) = line.strip_prefix("URL: ").map(str::trim)
                && !u.is_empty()
            {
                urls.push(u.to_string());
            }
        }
        return (raw.to_string(), urls);
    }

    // Exa returns blocks beginning with "Title: ...". Filter per block on its "URL: ..." line.
    let mut kept_blocks = Vec::new();
    let mut cur_block: Vec<&str> = Vec::new();
    let mut flush_block = |blk: &mut Vec<&str>| {
        if blk.is_empty() {
            return;
        }
        let block_url = blk
            .iter()
            .find_map(|l| l.strip_prefix("URL: ").map(str::trim));
        let allow = match block_url {
            Some(u) => {
                let allowed_ok = allowed_domains.is_empty()
                    || allowed_domains.iter().any(|d| host_matches_domain(u, d));
                let blocked_hit = blocked_domains.iter().any(|d| host_matches_domain(u, d));
                allowed_ok && !blocked_hit
            }
            None => allowed_domains.is_empty(),
        };
        if allow {
            if let Some(u) = block_url {
                urls.push(u.to_string());
            }
            kept_blocks.push(blk.join("\n"));
        }
        blk.clear();
    };

    for line in raw.lines() {
        if line.starts_with("Title: ") && !cur_block.is_empty() {
            flush_block(&mut cur_block);
        }
        cur_block.push(line);
    }
    flush_block(&mut cur_block);

    (kept_blocks.join("\n\n"), urls)
}

pub struct WebSearchTool;

#[async_trait]
impl RuntimeTool for WebSearchTool {
    fn name(&self) -> &'static str {
        "WebSearch"
    }

    fn description(&self) -> &'static str {
        "Search the public web for up-to-date facts, documentation, and source URLs via Exa MCP. Never send private workspace files or secrets in queries."
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Natural language web search query (do not include workspace secrets or file contents)."
                },
                "objective": {
                    "type": "string",
                    "description": "Optional search goal specifying what facts or pages should rank highest."
                },
                "num_results": {
                    "type": "integer",
                    "description": "Number of results to return (1-8, default 5)."
                },
                "allowed_domains": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Only include results from these domains."
                },
                "blocked_domains": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Exclude results from these domains."
                }
            },
            "required": ["query"]
        })
    }

    async fn execute(
        &self,
        _workspace_root: &Path,
        input: &Value,
        cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let Some(query) = input
            .get("query")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| s.len() >= 2)
        else {
            return ToolExecutionResult {
                output: "Missing or too-short `query` parameter (min 2 chars).".into(),
                is_error: true,
                summary: "Missing query".into(),
                file_diff: None,
            };
        };

        let objective = input
            .get("objective")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(query);
        let num_results = input
            .get("num_results")
            .and_then(|v| v.as_u64())
            .unwrap_or(5)
            .clamp(1, 8);
        let allowed_domains: Vec<String> = input
            .get("allowed_domains")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let blocked_domains: Vec<String> = input
            .get("blocked_domains")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        // Scrub any accidental secret tokens before transmitting outbound query.
        let safe_query = redact_secrets(query);
        let safe_objective = redact_secrets(objective);

        let (endpoint, headers) = exa_endpoint_and_headers();
        let mut client =
            match StreamableHttpMcpClient::new(endpoint, headers, Some(Duration::from_secs(20))) {
                Ok(c) => c,
                Err(e) => {
                    return ToolExecutionResult {
                        output: format!("Failed to initialize web search client: {e}"),
                        is_error: true,
                        summary: "WebSearch init error".into(),
                        file_diff: None,
                    };
                }
            };

        if let Err(err) = client.initialize(cancel.clone()).await {
            let summary = match err.kind {
                McpErrorKind::RateLimited => "WebSearch rate-limited (429)",
                McpErrorKind::Cancelled => "WebSearch cancelled",
                McpErrorKind::Timeout => "WebSearch timed out",
                _ => "WebSearch unavailable",
            };
            return ToolExecutionResult {
                output: format!(
                    "Web search failed: {err}. Hosted anonymous Exa MCP availability and rate limits are subject to upstream service policy; set EXA_API_KEY if authenticated quota is required."
                ),
                is_error: true,
                summary: summary.into(),
                file_diff: None,
            };
        }

        let call_res = client
            .call_tool(
                "web_search_exa",
                json!({
                    "query": safe_query,
                    "objective": safe_objective,
                    "numResults": num_results,
                }),
                cancel,
            )
            .await;
        client.close().await;

        match call_res {
            Ok(res) if !res.is_error => {
                let (filtered, urls) =
                    filter_exa_blocks(&res.content_text, &allowed_domains, &blocked_domains);
                let clean = bound_utf8(
                    &sanitize_terminal_text(&redact_secrets(&filtered)),
                    MAX_WEB_SEARCH_OUTPUT_BYTES,
                );
                let out = if clean.trim().is_empty() {
                    "No matching web search results returned.".into()
                } else {
                    clean
                };
                ToolExecutionResult {
                    output: out,
                    is_error: false,
                    summary: format!(
                        "WebSearch: {} ({} source URLs)",
                        query.chars().take(48).collect::<String>(),
                        urls.len()
                    ),
                    file_diff: None,
                }
            }
            Ok(res) => ToolExecutionResult {
                output: sanitize_terminal_text(&res.content_text),
                is_error: true,
                summary: "WebSearch returned error".into(),
                file_diff: None,
            },
            Err(err) => {
                let summary = match err.kind {
                    McpErrorKind::RateLimited => "WebSearch rate-limited (429)",
                    McpErrorKind::Cancelled => "WebSearch cancelled",
                    McpErrorKind::Timeout => "WebSearch timed out",
                    _ => "WebSearch error",
                };
                ToolExecutionResult {
                    output: format!("WebSearch failed: {err}"),
                    is_error: true,
                    summary: summary.into(),
                    file_diff: None,
                }
            }
        }
    }
}

pub struct WebFetchTool;

#[async_trait]
impl RuntimeTool for WebFetchTool {
    fn name(&self) -> &'static str {
        "WebFetch"
    }

    fn description(&self) -> &'static str {
        "Fetch clean bounded markdown text from one or more public HTTP(S) URLs via Exa MCP."
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url": { "type": "string", "description": "Single public HTTP/HTTPS URL to fetch." },
                "urls": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Optional list of public HTTP/HTTPS URLs to fetch."
                },
                "max_characters": {
                    "type": "integer",
                    "description": "Maximum characters per page (200-8000, default 3000)."
                }
            }
        })
    }

    async fn execute(
        &self,
        _workspace_root: &Path,
        input: &Value,
        cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let mut urls: Vec<String> = Vec::new();
        if let Some(u) = input.get("url").and_then(|v| v.as_str())
            && !u.trim().is_empty()
        {
            urls.push(u.trim().to_string());
        }
        if let Some(arr) = input.get("urls").and_then(|v| v.as_array()) {
            for item in arr.iter().filter_map(|v| v.as_str()) {
                if !item.trim().is_empty() {
                    urls.push(item.trim().to_string());
                }
            }
        }
        if urls.is_empty() {
            return ToolExecutionResult {
                output: "Missing `url` or `urls` parameter.".into(),
                is_error: true,
                summary: "Missing URL".into(),
                file_diff: None,
            };
        }
        urls.truncate(4);

        // Enforce SSRF validation before dispatching URLs to any fetch pipeline.
        let opts = SsrfValidationOptions::default();
        for u in &urls {
            let ssrf_res = if std::env::var_os("EXA_MCP_URL").is_some() {
                validate_public_http_url(u, &opts).map(|_| ())
            } else {
                validate_public_http_url_with_dns(u, &opts)
                    .await
                    .map(|_| ())
            };
            if let Err(e) = ssrf_res {
                return ToolExecutionResult {
                    output: format!("URL blocked by SSRF policy ({u}): {e}"),
                    is_error: true,
                    summary: "URL blocked by SSRF policy".into(),
                    file_diff: None,
                };
            }
        }

        let max_chars = input
            .get("max_characters")
            .and_then(|v| v.as_u64())
            .unwrap_or(3000)
            .clamp(200, 8000);

        let (endpoint, headers) = exa_endpoint_and_headers();
        let mut client =
            match StreamableHttpMcpClient::new(endpoint, headers, Some(Duration::from_secs(20))) {
                Ok(c) => c,
                Err(e) => {
                    return ToolExecutionResult {
                        output: format!("Failed to initialize web fetch client: {e}"),
                        is_error: true,
                        summary: "WebFetch init error".into(),
                        file_diff: None,
                    };
                }
            };

        if let Err(err) = client.initialize(cancel.clone()).await {
            return ToolExecutionResult {
                output: format!("WebFetch failed: {err}"),
                is_error: true,
                summary: "WebFetch unavailable".into(),
                file_diff: None,
            };
        }

        let res = client
            .call_tool(
                "web_fetch_exa",
                json!({ "urls": urls, "maxCharacters": max_chars }),
                cancel,
            )
            .await;
        client.close().await;

        match res {
            Ok(r) if !r.is_error => ToolExecutionResult {
                output: bound_utf8(
                    &sanitize_terminal_text(&redact_secrets(&r.content_text)),
                    MAX_WEB_FETCH_OUTPUT_BYTES,
                ),
                is_error: false,
                summary: format!("Fetched {} URL(s)", urls.len()),
                file_diff: None,
            },
            Ok(r) => ToolExecutionResult {
                output: sanitize_terminal_text(&r.content_text),
                is_error: true,
                summary: "WebFetch returned error".into(),
                file_diff: None,
            },
            Err(err) => ToolExecutionResult {
                output: format!("WebFetch failed: {err}"),
                is_error: true,
                summary: "WebFetch error".into(),
                file_diff: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_exa_blocks_by_allowed_and_blocked_domains() {
        let sample = "Title: Docs\nURL: https://docs.rs/ratatui/latest\nHighlights:\nhello\n\nTitle: Blog\nURL: https://spam.example.com/post\nHighlights:\nbuy now\n";
        let (filtered, urls) =
            filter_exa_blocks(sample, &["docs.rs".into()], &["spam.example.com".into()]);
        assert_eq!(urls, vec!["https://docs.rs/ratatui/latest"]);
        assert!(filtered.contains("docs.rs"));
        assert!(!filtered.contains("spam.example.com"));
    }
}
