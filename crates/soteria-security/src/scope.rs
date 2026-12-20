//! Execution scope and egress authorization policy (`src/security/scopePolicy.ts`).

use crate::ssrf::{SsrfValidationOptions, validate_public_http_url};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use soteria_core::workbench::{ExecutionProfile, NetworkEgressClass, Scope};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PolicyDenyCode {
    ScopeRevoked,
    EgressDenied,
    TargetOutOfScope,
    SsrfBlocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allowed {
        reason: String,
    },
    Denied {
        code: PolicyDenyCode,
        reason: String,
    },
}

impl PolicyDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed { .. })
    }
}

pub fn create_default_inspection_scope(workspace_roots: Vec<String>) -> Scope {
    let now = Utc::now().to_rfc3339();
    Scope {
        id: "default-scope".into(),
        created_at: now.clone(),
        updated_at: now,
        authorized_targets: Vec::new(),
        allowed_domains: Vec::new(),
        allowed_cidrs: Vec::new(),
        allow_private_networks: false,
        workspace_roots,
        network_egress: NetworkEgressClass::TargetOnly,
        execution_profile: ExecutionProfile::NetworkTargetOnly,
        active: true,
    }
}

pub fn evaluate_network_egress_policy(
    scope: &Scope,
    required_egress: NetworkEgressClass,
    target_url: Option<&str>,
    revoked: bool,
) -> PolicyDecision {
    if revoked || !scope.active {
        return PolicyDecision::Denied {
            code: PolicyDenyCode::ScopeRevoked,
            reason: "Network access denied because the authorization is inactive or revoked."
                .into(),
        };
    }

    if required_egress > scope.network_egress {
        return PolicyDecision::Denied {
            code: PolicyDenyCode::EgressDenied,
            reason: format!(
                "Tool requires network={required_egress:?} but active scope permits network={:?}.",
                scope.network_egress
            ),
        };
    }

    if let Some(url) = target_url {
        let ssrf_opts = SsrfValidationOptions {
            allow_private_or_loopback: scope.allow_private_networks,
            allowed_hosts: scope.allowed_domains.clone(),
            allowed_cidrs: scope.allowed_cidrs.clone(),
        };
        let parsed = match validate_public_http_url(url, &ssrf_opts) {
            Ok(u) => u,
            Err(reason) => {
                return PolicyDecision::Denied {
                    code: PolicyDenyCode::SsrfBlocked,
                    reason,
                };
            }
        };

        if scope.network_egress == NetworkEgressClass::TargetOnly
            && !scope.allowed_domains.is_empty()
        {
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            let matches = scope.allowed_domains.iter().any(|domain| {
                let d = domain.to_ascii_lowercase();
                host == d || host.ends_with(&format!(".{d}"))
            });
            if !matches {
                return PolicyDecision::Denied {
                    code: PolicyDenyCode::TargetOutOfScope,
                    reason: format!(
                        "Host \"{host}\" is outside authorized scope domains [{}].",
                        scope.allowed_domains.join(", ")
                    ),
                };
            }
        }
    }

    PolicyDecision::Allowed {
        reason: "Permitted by active scope policy".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSubmissionAssessment {
    pub url: String,
    pub redacted_url: String,
    pub has_query_parameters: bool,
    pub sensitive_param_names: Vec<String>,
    pub requires_approval: bool,
}

pub fn assess_external_url_submission(
    raw_url: &str,
) -> Result<ExternalSubmissionAssessment, String> {
    let parsed = Url::parse(raw_url).map_err(|e| format!("Invalid URL: {e}"))?;
    let mut sensitive = Vec::new();
    let mut has_query = false;
    let mut redacted = parsed.clone();

    fn private_field(name: &str) -> bool {
        let key = name.to_ascii_lowercase();
        match key.as_str() {
            "email" | "user" | "session" | "sessionid" | "sig" | "signature" | "auth" | "code"
            | "passwd" | "password" => true,
            _ => ["key", "secret", "token"]
                .iter()
                .any(|part| key.contains(part)),
        }
    }

    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    if !pairs.is_empty() {
        has_query = true;
        let mut qp = redacted.query_pairs_mut();
        qp.clear();
        for (k, v) in &pairs {
            if private_field(k) {
                if !sensitive.contains(k) {
                    sensitive.push(k.clone());
                }
                qp.append_pair(k, "[REDACTED]");
            } else {
                qp.append_pair(k, v);
            }
        }
    }

    Ok(ExternalSubmissionAssessment {
        url: parsed.to_string(),
        redacted_url: redacted.to_string(),
        has_query_parameters: has_query,
        sensitive_param_names: sensitive,
        requires_approval: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_scope_domains_and_redacts_sensitive_query_params() {
        let mut scope = create_default_inspection_scope(vec!["/tmp/ws".into()]);
        scope.allowed_domains = vec!["example.com".into()];
        assert!(
            evaluate_network_egress_policy(
                &scope,
                NetworkEgressClass::TargetOnly,
                Some("https://sub.example.com/a"),
                false
            )
            .is_allowed()
        );
        assert!(
            !evaluate_network_egress_policy(
                &scope,
                NetworkEgressClass::TargetOnly,
                Some("https://evil.org/"),
                false
            )
            .is_allowed()
        );

        let assessed = assess_external_url_submission("https://example.com/cb?token=abc123&page=1")
            .expect("assess");
        assert!(assessed.has_query_parameters);
        assert_eq!(assessed.sensitive_param_names, vec!["token"]);
        assert!(
            assessed.redacted_url.contains("token=%5BREDACTED%5D")
                || assessed.redacted_url.contains("[REDACTED]")
        );
    }
}

#[test]
fn query_mask_preserves_multiplicity_and_key_case() {
    let a =
        assess_external_url_submission("https://example.invalid/?XKey=a&XKey=b&User=c&user=d&id=e")
            .unwrap();
    assert_eq!(a.sensitive_param_names, ["XKey", "User", "user"]);
    assert_eq!(a.redacted_url.matches("%5BREDACTED%5D").count(), 4);
    assert!(a.redacted_url.ends_with("id=e"));
}
