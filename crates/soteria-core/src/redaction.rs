//! Secret redaction and untrusted terminal escape-sequence sanitization.

use regex::Regex;
use std::sync::LazyLock;

static SECRET_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        Regex::new(r"sk-(?:proj-|svcacct-)?[A-Za-z0-9\-_]{16,}").unwrap(),
        Regex::new(r"gh[pousr]_[A-Za-z0-9]{16,}").unwrap(),
        Regex::new(r"github_pat_[A-Za-z0-9_]{20,}").unwrap(),
        Regex::new(r"AIza[0-9A-Za-z\-_]{20,}").unwrap(),
        Regex::new(r"(?i)(authorization:\s*bearer\s+)[^\s\r\n]+").unwrap(),
    ]
});

static ANSI_CONTROL_RE: LazyLock<Regex> = LazyLock::new(|| {
    // Strip CSI, OSC (BEL or ST terminated), and stray C0/C1 control sequences except \n and \t.
    Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]|[\x00-\x08\x0b-\x1f\x7f]").unwrap()
});

/// Strips ANSI/OSC escape sequences and dangerous terminal control bytes from untrusted content.
pub fn sanitize_terminal_text(input: &str) -> String {
    ANSI_CONTROL_RE.replace_all(input, "").into_owned()
}

// Scan the vendor family first. Its shorter minimum takes precedence over
// generic keys. Only ASCII payload bytes can enter the four-byte suffix.
fn mask_vendor_keys(mut rest: &str) -> String {
    const PREFIX: &str = "sk-ant-";
    let mut result = String::with_capacity(rest.len());
    while let Some((plain, tail)) = rest.split_once(PREFIX) {
        result.push_str(plain);
        let width = tail
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            .count();
        if width < 10 {
            result.push_str(PREFIX);
            rest = tail;
        } else {
            result.push_str(&PREFIX[..4]);
            result.push_str("***");
            result.push_str(&tail[width - 4..width]);
            rest = &tail[width..];
        }
    }
    result.push_str(rest);
    result
}

/// Masks known credential/token formats before writing to logs, UI, artifacts, or events.
pub fn redact_secrets(input: &str) -> String {
    let mut out = mask_vendor_keys(input);
    for (idx, pat) in SECRET_PATTERNS.iter().enumerate() {
        if idx == SECRET_PATTERNS.len() - 1 {
            out = pat.replace_all(&out, "${1}[REDACTED]").into_owned();
        } else {
            out = pat
                .replace_all(&out, |caps: &regex::Captures<'_>| {
                    let s = caps.get(0).map(|m| m.as_str()).unwrap_or("");
                    if s.len() <= 8 {
                        "[REDACTED]".to_string()
                    } else {
                        format!("{}***{}", &s[..4], &s[s.len() - 4..])
                    }
                })
                .into_owned();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_osc_and_csi_escape_sequences() {
        let dirty = "ok\x1b]8;;https://evil.example\x07click\x1b[31mred\x1b[0m\nnext\tline";
        assert_eq!(sanitize_terminal_text(dirty), "okclickred\nnext\tline");
    }

    #[test]
    fn redacts_tokens_and_auth_headers() {
        let raw = "key=sk-ant-api03-abcdefghijklmnop Authorization: Bearer secret_token_12345";
        let masked = redact_secrets(raw);
        assert!(!masked.contains("abcdefghijklmnop"));
        assert!(!masked.contains("secret_token_12345"));
        assert!(masked.contains("Authorization: Bearer [REDACTED]"));
    }
}

#[test]
fn vendor_key_threshold_is_ascii_only() {
    let marker = "sk-ant-";
    let short = format!("{marker}123456789λ");
    assert_eq!(redact_secrets(&short), short);
    assert_eq!(
        redact_secrets(&format!("{marker}12345678_-λ")),
        "sk-a***78_-λ"
    );
}
