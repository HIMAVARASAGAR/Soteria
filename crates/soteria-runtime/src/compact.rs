//! Bounded transcript summaries with optional best-effort text indexing.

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

enum Entry<'a> {
    Note {
        role: &'static str,
        text: &'a str,
    },
    Result {
        name: &'a str,
        text: &'a str,
        failed: bool,
    },
}

impl<'a> Entry<'a> {
    fn extract(message: &'a ProviderMessage) -> Option<Self> {
        use ProviderMessage::*;
        Some(match message {
            Tool {
                name,
                content,
                is_error,
                ..
            } => Self::Result {
                name,
                text: content,
                failed: *is_error,
            },
            Assistant { content, .. } => Self::Note {
                role: "assistant",
                text: content.as_deref()?,
            },
            System { .. } => return None,
            User { content } | UserMultimodal { content, .. } => Self::Note {
                role: "user",
                text: content,
            },
        })
    }

    fn index_record(&self, stamp: &str) -> MemoryIngestItem {
        let (role, content) = match self {
            Self::Note { role, text } => (role.to_string(), text.to_string()),
            Self::Result { name, text, .. } => (format!("tool:{name}"), text.to_string()),
        };
        MemoryIngestItem {
            role,
            content,
            timestamp: stamp.into(),
            id: Uuid::new_v4().to_string(),
            is_tool_output: matches!(self, Self::Result { .. }),
        }
    }

    fn excerpt(&self) -> Option<String> {
        match self {
            Self::Result { name, failed, .. } => {
                let status = if *failed { "error" } else { "ok" };
                Some(format!("- Tool `{name}` ({status})"))
            }
            Self::Note { role, text } => {
                let heading = if *role == "user" { "User" } else { "Assistant" };
                let first = text.lines().next().filter(|l| !l.is_empty())?;
                let end = first
                    .char_indices()
                    .nth(120)
                    .map_or(first.len(), |(n, _)| n);
                Some(format!("- {heading}: {}", &first[..end]))
            }
        }
    }
}

pub fn compact_conversation_history(
    session_id: &str,
    messages: &mut Vec<ProviderMessage>,
    keep_recent: usize,
    memory: Option<&VirtualConversationMemory>,
) -> Option<CompactionOutcome> {
    let count = messages.len().checked_sub(keep_recent)?;
    if count < 2 || messages.len() < 3 {
        return None;
    }
    let (prefix, tail) = messages.split_at(count);
    let entries = prefix.iter().filter_map(Entry::extract);
    if let Some(index) = memory {
        let stamp = Utc::now().to_rfc3339();
        let batch: Vec<_> = entries.clone().map(|e| e.index_record(&stamp)).collect();
        // Index availability has never been a prerequisite for compaction.
        let _ = index.ingest_items(session_id, &batch);
    }
    let lines = entries
        .filter_map(|e| e.excerpt())
        .take(14)
        .collect::<Vec<_>>();
    let anchor = ProviderMessage::System {
        content: format!(
            "[Compacted {count} prior messages — searchable via virtual memory]\n{}",
            lines.join("\n")
        ),
    };
    let kept: u64 = tail.iter().map(estimate_message_tokens).sum();
    let outcome = CompactionOutcome {
        compacted_messages: count,
        remaining_messages: tail.len() + 1,
        tokens_before: kept + prefix.iter().map(estimate_message_tokens).sum::<u64>(),
        tokens_after: kept + estimate_message_tokens(&anchor),
    };
    messages.splice(..count, [anchor]);
    Some(outcome)
}

pub fn estimate_message_tokens(msg: &ProviderMessage) -> u64 {
    use ProviderMessage::*;
    let (body, extra) = match msg {
        Assistant {
            content,
            tool_calls,
        } => {
            let mut cost = 0;
            for call in tool_calls {
                cost += estimate_text_tokens(&call.name);
                cost += estimate_text_tokens(&call.arguments.to_string());
            }
            (content.as_deref(), cost)
        }
        Tool { name, content, .. } => (Some(content.as_str()), estimate_text_tokens(name)),
        UserMultimodal {
            content, images, ..
        } => (Some(content.as_str()), 1105 * images.len() as u64),
        User { content } | System { content } => (Some(content.as_str()), 0),
    };
    4 + extra + body.map_or(0, estimate_text_tokens)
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

#[cfg(test)]
mod regression {
    use super::*;
    use ProviderMessage::*;
    fn note(s: &str) -> ProviderMessage {
        User { content: s.into() }
    }
    #[test]
    fn no_op_thresholds_and_empty_summary() {
        let mut v = vec![
            System {
                content: "policy".into(),
            },
            Assistant {
                content: None,
                tool_calls: vec![],
            },
        ];
        assert!(compact_conversation_history("q", &mut v, 0, None).is_none());
        v.push(note("tail"));
        for k in [2, 3, usize::MAX] {
            assert!(compact_conversation_history("q", &mut v, k, None).is_none());
        }
        let result = compact_conversation_history("q", &mut v, 1, None).unwrap();
        assert_eq!(result.compacted_messages, 2);
        assert!(matches!(&v[0],System{content} if content.ends_with("]\n")));
        assert!(matches!(&v[1],User{content} if content=="tail"));
    }

    #[test]
    fn limits_apply_to_summary_only() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let memory = VirtualConversationMemory::open_in_dir(&dir);
        let mut v = vec![note(&"λ".repeat(121)), note("\nskip")];
        for j in 0..15 {
            v.push(note(&format!("round {j}")));
        }
        v.push(note("violetneedle"));
        let out = compact_conversation_history("sample", &mut v, 0, Some(&memory)).unwrap();
        let System { content } = &v[0] else { panic!() };
        assert_eq!(content.lines().count(), 15);
        assert_eq!(content.matches('λ').count(), 120);
        assert!(!content.contains("violetneedle"));
        assert_eq!(out.remaining_messages, 1);
        assert_eq!(
            memory
                .search("violetneedle", Some("sample"), 3, false)
                .unwrap()
                .len(),
            1
        );
        drop(memory);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unavailable_index_does_not_block_compaction() {
        let path = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::File::create_new(&path).unwrap();
        let index = VirtualConversationMemory::open_in_dir(&path);
        assert!(index.ensure_ready().is_err());
        let mut rows = vec![note("a"), note("b"), note("c")];
        assert!(compact_conversation_history("offline", &mut rows, 1, Some(&index)).is_some());
        assert_eq!(rows.len(), 2);
        std::fs::remove_file(path).unwrap();
    }
}
