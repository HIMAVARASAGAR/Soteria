//! Streaming `<think>` tag filter (`src/services/api/thinkTagSanitizer.ts`) and
//! defensive tool argument normalization (`src/services/api/toolArgumentNormalization.ts`).

use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

const TAG_NAMES: &[&str] = &[
    "think",
    "thinking",
    "reasoning",
    "thought",
    "reasoning_scratchpad",
];
const MAX_PARTIAL_TAG: usize = 64;

static OPEN_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<\s*(?:think|thinking|reasoning|thought|reasoning_scratchpad)\b[^>]*>")
        .unwrap()
});
static CLOSE_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<\s*/\s*(?:think|thinking|reasoning|thought|reasoning_scratchpad)\s*>")
        .unwrap()
});
static PARTIAL_TAG_TAIL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^<\s*/?\s*([a-zA-Z_]\w*)?\s*$").unwrap());
static LIKELY_OBJ_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*\{\s*['"]?\w+['"]?\s*:"#).unwrap());

/// Streaming state machine separating `<think>...</think>` blocks from visible assistant text.
#[derive(Debug, Default)]
pub struct ThinkTagFilter {
    inside: bool,
    buffer: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ThinkFilterOutput {
    pub visible: String,
    pub thinking: String,
}

impl ThinkTagFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, chunk: &str) -> ThinkFilterOutput {
        let mut out = ThinkFilterOutput::default();
        if chunk.is_empty() {
            return out;
        }
        self.buffer.push_str(chunk);

        while !self.buffer.is_empty() {
            if !self.inside {
                if let Some(m) = OPEN_TAG_RE.find(&self.buffer) {
                    out.visible.push_str(&self.buffer[..m.start()]);
                    let rest = self.buffer[m.end()..].to_string();
                    self.buffer = rest;
                    self.inside = true;
                    continue;
                }
                if let Some(partial_start) = find_partial_tag_start(&self.buffer) {
                    out.visible.push_str(&self.buffer[..partial_start]);
                    self.buffer = self.buffer[partial_start..].to_string();
                    break;
                }
                out.visible.push_str(&self.buffer);
                self.buffer.clear();
            } else if let Some(m) = CLOSE_TAG_RE.find(&self.buffer) {
                out.thinking.push_str(&self.buffer[..m.start()]);
                let rest = self.buffer[m.end()..].to_string();
                self.buffer = rest;
                self.inside = false;
            } else if let Some(partial_start) = find_partial_tag_start(&self.buffer) {
                out.thinking.push_str(&self.buffer[..partial_start]);
                self.buffer = self.buffer[partial_start..].to_string();
                break;
            } else {
                out.thinking.push_str(&self.buffer);
                self.buffer.clear();
            }
        }
        out
    }

    pub fn flush(&mut self) -> ThinkFilterOutput {
        let mut out = ThinkFilterOutput::default();
        if !self.buffer.is_empty() {
            if self.inside {
                // Prefer holding incomplete tag fragment inside thinking rather than leaking it to visible output.
                out.thinking.push_str(&self.buffer);
            } else if !self.buffer.trim_start().starts_with('<') {
                out.visible.push_str(&self.buffer);
            }
            self.buffer.clear();
        }
        self.inside = false;
        out
    }
}

fn find_partial_tag_start(s: &str) -> Option<usize> {
    let last_lt = s.rfind('<')?;
    if s[last_lt..].contains('>') {
        return None;
    }
    let tail = &s[last_lt..];
    if tail.len() > MAX_PARTIAL_TAG {
        return None;
    }
    let caps = PARTIAL_TAG_TAIL_RE.captures(tail)?;
    let partial_name = caps
        .get(1)
        .map(|m| m.as_str().to_ascii_lowercase())
        .unwrap_or_default();
    if partial_name.is_empty() || TAG_NAMES.iter().any(|n| n.starts_with(&partial_name)) {
        Some(last_lt)
    } else {
        None
    }
}

fn plain_string_field_for_tool(tool_name: &str) -> Option<&'static str> {
    match tool_name {
        "Bash" => Some("command"),
        "Read" | "Write" | "Edit" => Some("file_path"),
        "Glob" | "Grep" => Some("pattern"),
        _ => None,
    }
}

/// Normalizes provider tool call argument strings cleanly without wrapping broken `{...` JSON objects.
pub fn normalize_tool_arguments(tool_name: &str, raw_args: &str) -> Value {
    if raw_args.trim().is_empty() {
        return Value::Object(Map::new());
    }
    match serde_json::from_str::<Value>(raw_args) {
        Ok(Value::Object(map)) => Value::Object(map),
        Ok(Value::String(s)) if !s.trim().is_empty() => {
            if let Some(field) = plain_string_field_for_tool(tool_name) {
                let mut m = Map::new();
                m.insert(field.into(), Value::String(s));
                Value::Object(m)
            } else {
                Value::String(s)
            }
        }
        Ok(other) => other,
        Err(_) => {
            if LIKELY_OBJ_RE.is_match(raw_args) {
                return Value::Object(Map::new());
            }
            if let Some(field) = plain_string_field_for_tool(tool_name) {
                let mut m = Map::new();
                m.insert(field.into(), Value::String(raw_args.to_string()));
                Value::Object(m)
            } else {
                Value::Object(Map::new())
            }
        }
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
