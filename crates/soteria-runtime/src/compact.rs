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
            Self::Result { name, text, failed } => {
                if *failed {
                    let snippet = text
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("unknown error");
                    let end = snippet
                        .char_indices()
                        .nth(140)
                        .map_or(snippet.len(), |(n, _)| n);
                    Some(format!("- Tool `{name}` (error): {}", &snippet[..end]))
                } else {
                    Some(format!("- Tool `{name}` (ok)"))
                }
            }
            Self::Note { role, text } => {
                if *role == "user" {
                    let collapsed = text
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if collapsed.is_empty() {
                        return None;
                    }
                    let end = collapsed
                        .char_indices()
                        .nth(400)
                        .map_or(collapsed.len(), |(n, _)| n);
                    Some(format!("- User: {}", &collapsed[..end]))
                } else {
                    let first = text.lines().find(|l| !l.trim().is_empty())?.trim();
                    let end = first
                        .char_indices()
                        .nth(160)
                        .map_or(first.len(), |(n, _)| n);
                    Some(format!("- Assistant: {}", &first[..end]))
                }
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
    let mut count = messages.len().checked_sub(keep_recent)?;
    // Never split an Assistant(tool_calls) message from its corresponding Tool result messages.
    while count > 0 && matches!(messages.get(count), Some(ProviderMessage::Tool { .. })) {
        count -= 1;
    }
    if count < 2 || messages.len() < 3 {
        return None;
    }
    let (prefix, tail) = messages.split_at(count);

    // Carry forward prior `[Compacted ...]` summary lines so re-compaction is non-destructive.
    let mut prior_summary_lines: Vec<String> = Vec::new();
    for msg in prefix {
        if let ProviderMessage::System { content } = msg
            && content.starts_with("[Compacted ")
        {
            for line in content.lines().skip(1) {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    prior_summary_lines.push(trimmed.to_string());
                }
            }
        }
    }
    if prior_summary_lines.len() > 8 {
        let drop_n = prior_summary_lines.len() - 8;
        prior_summary_lines.drain(..drop_n);
    }

    let entries = prefix.iter().filter_map(Entry::extract);
    if let Some(index) = memory {
        let stamp = Utc::now().to_rfc3339();
        let batch: Vec<_> = entries.clone().map(|e| e.index_record(&stamp)).collect();
        // Index availability has never been a prerequisite for compaction.
        let _ = index.ingest_items(session_id, &batch);
    }
    let mut lines = prior_summary_lines;
    lines.extend(entries.filter_map(|e| e.excerpt()).take(14));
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
        let mut v = vec![note(&"λ".repeat(401)), note("   \n   ")];
        for j in 0..15 {
            v.push(note(&format!("round {j}")));
        }
        v.push(note("violetneedle"));
        let out = compact_conversation_history("sample", &mut v, 0, Some(&memory)).unwrap();
        let System { content } = &v[0] else { panic!() };
        assert_eq!(content.lines().count(), 15);
        assert_eq!(content.matches('λ').count(), 400);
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

    #[test]
    fn compaction_preserves_tool_call_pair_boundary_and_carries_forward_prior_summary() {
        use soteria_providers::ToolCallItem;

        let mut msgs = vec![
            User {
                content: "First task: inspect Cargo.toml\nand check edition".into(),
            },
            Assistant {
                content: Some("Inspecting Cargo.toml".into()),
                tool_calls: vec![],
            },
            User {
                content: "Now read src/lib.rs".into(),
            },
            Assistant {
                content: None,
                tool_calls: vec![ToolCallItem {
                    id: "tc_1".into(),
                    name: "Read".into(),
                    arguments: serde_json::json!({"file_path": "src/lib.rs"}),
                    thought_signature: None,
                }],
            },
            Tool {
                tool_call_id: "tc_1".into(),
                name: "Read".into(),
                content: "1 | pub fn hello() {}".into(),
                is_error: false,
            },
            Assistant {
                content: Some("Done reading.".into()),
                tool_calls: vec![],
            },
        ];

        // keep_recent = 2 would naively split right between Assistant(tc_1) and Tool(tc_1).
        // Compaction MUST pull Assistant(tc_1) into the kept tail so tail never starts with Tool.
        let out = compact_conversation_history("s-tool-pair", &mut msgs, 2, None).unwrap();
        assert_eq!(out.compacted_messages, 3);
        assert!(
            matches!(&msgs[0], System { content } if content.contains("First task: inspect Cargo.toml and check edition"))
        );
        assert!(matches!(
            &msgs[1],
            Assistant { tool_calls, .. } if tool_calls.len() == 1 && tool_calls[0].id == "tc_1"
        ));
        assert!(matches!(&msgs[2], Tool { tool_call_id, .. } if tool_call_id == "tc_1"));

        // Add more messages and re-compact: prior `[Compacted ...]` summary lines MUST carry forward!
        msgs.push(User {
            content: "Next step: run tests".into(),
        });
        msgs.push(Assistant {
            content: Some("Tests passed.".into()),
            tool_calls: vec![],
        });
        let out2 = compact_conversation_history("s-tool-pair", &mut msgs, 2, None).unwrap();
        assert!(out2.compacted_messages >= 2);
        let System { content } = &msgs[0] else {
            panic!("expected compacted system anchor");
        };
        assert!(
            content.contains("First task: inspect Cargo.toml and check edition"),
            "prior summary line was lost on re-compaction: {content}"
        );
    }

    #[test]
    fn compaction_preserves_tool_error_snippets() {
        let mut msgs = vec![
            User {
                content: "Run cargo test".into(),
            },
            Tool {
                tool_call_id: "tc_err".into(),
                name: "Bash".into(),
                content: "error[E0308]: mismatched types in src/main.rs:42\nmore details".into(),
                is_error: true,
            },
            Assistant {
                content: Some("Fixing type mismatch".into()),
                tool_calls: vec![],
            },
            User {
                content: "Proceed".into(),
            },
        ];
        compact_conversation_history("s-err", &mut msgs, 1, None).unwrap();
        let System { content } = &msgs[0] else {
            panic!("expected compacted system anchor");
        };
        assert!(
            content
                .contains("Tool `Bash` (error): error[E0308]: mismatched types in src/main.rs:42"),
            "failed tool excerpt lost error snippet: {content}"
        );
    }
}
