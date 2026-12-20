//! Separate streamed reasoning from display text and decode provider arguments.

use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

// Match names separately from framing. Use Unicode word boundaries for complete tags.
const NAMES: [&str; 5] = [
    "reasoning_scratchpad",
    "reasoning",
    "thinking",
    "think",
    "thought",
];
static NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i)^(?:{})\b", NAMES.join("|"))).expect("fixed name vocabulary")
});

#[derive(Default, Debug)]
pub struct ThinkTagFilter {
    private: bool,
    pending: String,
}

#[derive(Default, Debug, Eq, PartialEq)]
pub struct ThinkFilterOutput {
    pub visible: String,
    pub thinking: String,
}

impl ThinkFilterOutput {
    fn append(&mut self, private: bool, text: &str) {
        let destination = if private {
            &mut self.thinking
        } else {
            &mut self.visible
        };
        destination.push_str(text);
    }
}

// The input ends immediately before a '>'. Only the expected direction switches channels.
fn delimiter(frame: &str, private: bool) -> Option<usize> {
    frame.match_indices('<').find_map(|(pos, _)| {
        let token = frame[pos + 1..].trim_start();
        let body = if private {
            token.strip_prefix('/')?.trim_start()
        } else {
            token
        };
        let end = NAME.find(body)?.end();
        (!private || body[end..].trim().is_empty()).then_some(pos)
    })
}

fn pending_start(text: &str) -> Option<usize> {
    let (ready, suffix) = text.rsplit_once('<')?;
    if suffix.len() >= 64 {
        return None;
    }
    let word = suffix.trim();
    let prefix = word.strip_prefix('/').unwrap_or(word).trim_start();
    NAMES
        .iter()
        .any(|name| {
            name.as_bytes()
                .get(..prefix.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(prefix.as_bytes()))
        })
        .then_some(ready.len())
}

impl ThinkTagFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, chunk: &str) -> ThinkFilterOutput {
        let mut result = ThinkFilterOutput::default();
        self.pending.push_str(chunk);
        let mut tail = self.pending.as_str();
        while let Some((frame, rest)) = tail.split_once('>') {
            match delimiter(frame, self.private) {
                Some(offset) => {
                    result.append(self.private, &frame[..offset]);
                    self.private = !self.private;
                }
                None => result.append(self.private, &tail[..=frame.len()]),
            }
            tail = rest;
        }
        let ready = pending_start(tail).unwrap_or(tail.len());
        result.append(self.private, &tail[..ready]);
        let consumed = self.pending.len() - tail.len() + ready;
        self.pending.drain(..consumed);
        result
    }

    pub fn flush(&mut self) -> ThinkFilterOutput {
        let last = std::mem::take(self);
        ThinkFilterOutput {
            thinking: if last.private {
                last.pending
            } else {
                String::new()
            },
            visible: String::new(),
        }
    }
}

// A broken keyed object must not be interpreted as a plain tool argument.
fn has_key_prefix(text: &str) -> bool {
    static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w+$").expect("word class"));
    let Some((head, _)) = text
        .trim_start()
        .strip_prefix('{')
        .and_then(|s| s.split_once(':'))
    else {
        return false;
    };
    let key = head.trim();
    let bare = key.strip_prefix(['\'', '"']).unwrap_or(key);
    KEY.is_match(bare.strip_suffix(['\'', '"']).unwrap_or(bare))
}

pub fn normalize_tool_arguments(tool_name: &str, raw_args: &str) -> Value {
    let parsed = serde_json::from_str::<Value>(raw_args);
    let text = match &parsed {
        Ok(Value::String(s)) if !s.trim().is_empty() => s.as_str(),
        Err(_) if !raw_args.trim().is_empty() && !has_key_prefix(raw_args) => raw_args,
        _ => return parsed.unwrap_or_else(|_| json!({})),
    };
    match tool_name {
        "Grep" | "Glob" => json!({"pattern":text}),
        "Edit" | "Read" | "Write" => json!({"file_path":text}),
        "Bash" => json!({"command":text}),
        _ => parsed.unwrap_or_else(|_| json!({})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn think_filter_handles_chunk_split_tags() {
        let mut f = ThinkTagFilter::new();
        let a = f.feed("Hello <th");
        let b = f.feed("ink>secret plan</th");
        let c = f.feed("ink> world!");
        let d = f.flush();

        let visible = format!("{}{}{}{}", a.visible, b.visible, c.visible, d.visible);
        let thinking = format!("{}{}{}{}", a.thinking, b.thinking, c.thinking, d.thinking);
        assert_eq!(visible, "Hello  world!");
        assert_eq!(thinking, "secret plan");
    }

    #[test]
    fn normalizes_plain_strings_without_wrapping_broken_object_literals() {
        let v = normalize_tool_arguments("Read", "src/main.rs");
        assert_eq!(v["file_path"], "src/main.rs");

        let broken = normalize_tool_arguments("Read", r#"{"file_path": "unclosed"#);
        assert_eq!(broken, serde_json::json!({}));
    }
}

#[cfg(test)]
mod regression {
    use super::*;

    #[test]
    fn every_character_boundary_preserves_channels() {
        for tag in NAMES {
            let stream = format!("🌱<{tag}>λ</{tag}>終");
            for (i, _) in stream.char_indices() {
                let mut f = ThinkTagFilter::new();
                let a = f.feed(&stream[..i]);
                let b = f.feed(&stream[i..]);
                assert_eq!(a.visible + &b.visible, "🌱終");
                assert_eq!(a.thinking + &b.thinking, "λ");
                assert_eq!(f.flush(), ThinkFilterOutput::default());
            }
        }
    }

    #[test]
    fn mixed_delimiters_and_private_tail() {
        let mut f = ThinkTagFilter::new();
        let out = f.feed("a<ThInk mode='x'>b< / THOUGHT >c<reasoning>d</rea");
        assert_eq!(out.visible, "ac");
        assert_eq!(out.thinking, "bd");
        assert_eq!(f.flush().thinking, "</rea");
        assert_eq!(f.feed("after<th").visible, "after");
        assert_eq!(f.flush(), ThinkFilterOutput::default());
        assert_eq!(f.feed("<thinkable>literal").visible, "<thinkable>literal");
    }

    #[test]
    fn raw_and_decoded_input_have_distinct_contracts() {
        for (tool, field) in [
            ("Read", "file_path"),
            ("Write", "file_path"),
            ("Edit", "file_path"),
            ("Glob", "pattern"),
            ("Grep", "pattern"),
            ("Bash", "command"),
        ] {
            assert_eq!(normalize_tool_arguments(tool, " plain ")[field], " plain ");
            assert_eq!(normalize_tool_arguments(tool, r#""z""#)[field], "z");
            assert_eq!(normalize_tool_arguments(tool, " { 'k' : "), json!({}));
        }
        assert_eq!(normalize_tool_arguments("Other", "raw"), json!({}));
        assert_eq!(normalize_tool_arguments("Other", r#""raw""#), json!("raw"));
        assert_eq!(
            normalize_tool_arguments("Edit", "[1,true]"),
            json!([1, true])
        );
        assert_eq!(normalize_tool_arguments("Edit", " \n"), json!({}));
    }
}
