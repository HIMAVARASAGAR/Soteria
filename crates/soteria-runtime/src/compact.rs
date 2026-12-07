//! Deterministic history compaction and FTS5 archiving (`src/services/compact/*`).

use chrono::Utc;
use soteria_providers::ProviderMessage;
use soteria_storage::{MemoryIngestItem, VirtualConversationMemory};
use soteria_workbench::estimate_text_tokens;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct CompactionOutcome {
    pub compacted_messages: usize,
    pub remaining_messages: usize,
    pub tokens_before: u64,
    pub tokens_after: u64,
}

/// Archives older messages into FTS5 virtual memory and compresses them into a compact summary anchor,
/// keeping the most recent `keep_recent` messages intact.
pub fn compact_conversation_history(
    session_id: &str,
    messages: &mut Vec<ProviderMessage>,
    keep_recent: usize,
    memory: Option<&VirtualConversationMemory>,
) -> Option<CompactionOutcome> {
    if messages.len() <= keep_recent.max(2) {
        return None;
    }

    let split_idx = messages.len().saturating_sub(keep_recent);
    if split_idx < 2 {
        return None;
    }

    let tokens_before: u64 = messages.iter().map(estimate_message_tokens).sum();
    let older: Vec<ProviderMessage> = messages.drain(..split_idx).collect();

    if let Some(mem) = memory {
        let now = Utc::now().to_rfc3339();
        let items: Vec<MemoryIngestItem> = older
            .iter()
            .filter_map(|m| match m {
                ProviderMessage::User { content }
                | ProviderMessage::UserMultimodal { content, .. } => Some(MemoryIngestItem {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now.clone(),
                    role: "user".into(),
                    content: content.clone(),
                    is_tool_output: false,
                }),
                ProviderMessage::Assistant { content, .. } => {
                    content.as_ref().map(|c| MemoryIngestItem {
                        id: Uuid::new_v4().to_string(),
                        timestamp: now.clone(),
                        role: "assistant".into(),
                        content: c.clone(),
                        is_tool_output: false,
                    })
                }
                ProviderMessage::Tool { name, content, .. } => Some(MemoryIngestItem {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now.clone(),
                    role: format!("tool:{name}"),
                    content: content.clone(),
                    is_tool_output: true,
                }),
                ProviderMessage::System { .. } => None,
            })
            .collect();
        let _ = mem.ingest_items(session_id, &items);
    }

    let mut summary_bullets: Vec<String> = Vec::new();
    for m in &older {
        match m {
            ProviderMessage::User { content } | ProviderMessage::UserMultimodal { content, .. } => {
                let line: String = content
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect();
                if !line.is_empty() {
                    summary_bullets.push(format!("- User: {line}"));
                }
            }
            ProviderMessage::Assistant {
                content: Some(c), ..
            } => {
                let line: String = c.lines().next().unwrap_or("").chars().take(120).collect();
                if !line.is_empty() {
                    summary_bullets.push(format!("- Assistant: {line}"));
                }
            }
            ProviderMessage::Tool { name, is_error, .. } => {
                summary_bullets.push(format!(
                    "- Tool `{name}` ({})",
                    if *is_error { "error" } else { "ok" }
                ));
            }
            _ => {}
        }
        if summary_bullets.len() >= 14 {
            break;
        }
    }

    let summary_text = format!(
        "[Compacted {} prior messages — searchable via virtual memory]\n{}",
        older.len(),
        summary_bullets.join("\n")
    );
    messages.insert(
        0,
        ProviderMessage::System {
            content: summary_text,
        },
    );

    let tokens_after: u64 = messages.iter().map(estimate_message_tokens).sum();
    Some(CompactionOutcome {
        compacted_messages: older.len(),
        remaining_messages: messages.len(),
        tokens_before,
        tokens_after,
    })
}

pub fn estimate_message_tokens(msg: &ProviderMessage) -> u64 {
    match msg {
        ProviderMessage::System { content } | ProviderMessage::User { content } => {
            estimate_text_tokens(content) + 4
        }
        ProviderMessage::UserMultimodal {
            content, images, ..
        } => {
            // 1105 image tokens heuristic per high-detail image + text estimate
            estimate_text_tokens(content) + (images.len() as u64 * 1105) + 4
        }
        ProviderMessage::Assistant {
            content,
            tool_calls,
        } => {
            let txt = content.as_deref().map(estimate_text_tokens).unwrap_or(0);
            let tcs: u64 = tool_calls
                .iter()
                .map(|tc| {
                    estimate_text_tokens(&tc.name) + estimate_text_tokens(&tc.arguments.to_string())
                })
                .sum();
            txt + tcs + 4
        }
        ProviderMessage::Tool { name, content, .. } => {
            estimate_text_tokens(name) + estimate_text_tokens(content) + 4
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compaction_reduces_token_count_and_preserves_recent_turns() {
        let mut msgs: Vec<ProviderMessage> = (0..10)
            .map(|i| ProviderMessage::User {
                content: format!("Turn {i}: ") + &"x".repeat(400),
            })
            .collect();
        let outcome = compact_conversation_history("s1", &mut msgs, 4, None).unwrap();
        assert_eq!(outcome.compacted_messages, 6);
        assert_eq!(outcome.remaining_messages, 5); // 1 summary + 4 recent
        assert!(outcome.tokens_after < outcome.tokens_before);
    }
}
