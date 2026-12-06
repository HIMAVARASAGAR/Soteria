//! Strict SSRF validation across IPv4, IPv6, IPv4-mapped IPv6, and hostnames.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use thiserror::Error;
use url::Url;

#[derive(Debug, Clone, Default)]
pub struct SsrfValidationOptions {
    pub allow_private_or_loopback: bool,
    pub allowed_hosts: Vec<String>,
    pub allowed_cidrs: Vec<String>,
}

#[derive(Debug, Error)]
#[error("SSRF blocked for {target}{}: {reason}", resolved_address.as_deref().map(|a| format!(" ({a})")).unwrap_or_default())]
pub struct SsrfBlockedError {
    pub target: String,
    pub resolved_address: Option<String>,
    pub reason: String,
}

fn is_strict_blocked_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 0 // 0.0.0.0/8
        || a == 10 // RFC1918
        || (a == 100 && (64..=127).contains(&b)) // CGNAT / shared address space
        || a == 127 // loopback
        || (a == 169 && b == 254) // link-local / metadata
        || (a == 172 && (16..=31).contains(&b)) // RFC1918
        || (a == 192 && b == 168) // RFC1918
        || a >= 224 // multicast & reserved
}

fn is_strict_blocked_v6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_strict_blocked_v4(mapped);
    }
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return true;
    }
    let seg0 = ip.segments()[0];
    // fc00::/7 ULA or fe80::/10 link-local
    (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
}

pub fn is_strict_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_strict_blocked_v4(v4),
        IpAddr::V6(v6) => is_strict_blocked_v6(v6),
    }
}

pub fn is_strict_blocked_ip_str(raw: &str) -> bool {
    let clean = raw.trim().trim_start_matches('[').trim_end_matches(']');
    match clean.parse::<IpAddr>() {
        Ok(ip) => is_strict_blocked_ip(ip),
        Err(_) => true,
    }
}

fn is_host_explicitly_allowed(hostname: &str, options: &SsrfValidationOptions) -> bool {
    let lower = hostname.to_ascii_lowercase();
    options
        .allowed_hosts
        .iter()
        .any(|h| h.to_ascii_lowercase() == lower)
}

pub fn validate_public_http_url(
    raw_url: &str,
    options: &SsrfValidationOptions,
) -> Result<Url, String> {
    let parsed = Url::parse(raw_url).map_err(|_| "Malformed URL".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(format!("Unsupported URL scheme: {}", parsed.scheme()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Embedded credentials in URL are prohibited".to_string());
    }

    let hostname = parsed
        .host_str()
        .map(|h| {
            h.trim_start_matches('[')
                .trim_end_matches(']')
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if hostname.is_empty() {
        return Err("Missing hostname".to_string());
    }

    let explicitly_allowed = is_host_explicitly_allowed(&hostname, options);
    if !options.allow_private_or_loopback && !explicitly_allowed {
        if hostname == "localhost"
            || hostname.ends_with(".localhost")
            || hostname.ends_with(".local")
            || hostname.ends_with(".internal")
        {
            return Err(format!(
                "Local/internal hostname \"{hostname}\" blocked by SSRF policy"
            ));
        }
        if let Ok(ip) = hostname.parse::<IpAddr>() {
            if is_strict_blocked_ip(ip) {
                return Err(format!(
                    "Private, loopback, or metadata IP \"{hostname}\" blocked by SSRF policy"
                ));
            }
        } else if !hostname.contains('.') {
            return Err(format!(
                "Single-label hostname \"{hostname}\" blocked by SSRF policy"
            ));
        }
    }

    Ok(parsed)
}

/// Validates a URL statically AND resolves DNS to ensure no returned address falls into blocked private/loopback/metadata space.
pub async fn validate_public_http_url_with_dns(
    raw_url: &str,
    opts: &SsrfValidationOptions,
) -> Result<(Url, Vec<std::net::SocketAddr>), String> {
    let parsed = validate_public_http_url(raw_url, opts)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL missing host".to_string())?
        .trim_matches(['[', ']']);
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "URL missing port".to_string())?;

    if let Ok(ip) = host.parse::<IpAddr>() {
        if !opts.allow_private_or_loopback && is_strict_blocked_ip(ip) {
            return Err(format!("Blocked IP address: {ip}"));
        }
        return Ok((parsed.clone(), vec![std::net::SocketAddr::new(ip, port)]));
    }

    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("DNS resolution failed for {host}: {e}"))?
        .collect();

    if addrs.is_empty() {
        return Err(format!("DNS returned no addresses for {host}"));
    }

    if !opts.allow_private_or_loopback {
        for addr in &addrs {
            if is_strict_blocked_ip(addr.ip()) {
                return Err(format!(
                    "DNS resolved host \"{host}\" to blocked private/loopback/metadata IP {}",
                    addr.ip()
                ));
            }
        }
    }

    Ok((parsed, addrs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_rfc1918_metadata_cgnat_loopback_and_ipv6_mapped() {
        let opts = SsrfValidationOptions::default();
        for bad in [
            "http://127.0.0.1:8080/",
            "http://localhost/admin",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.5/",
            "http://100.100.100.200/",
            "http://172.16.5.4/",
            "http://192.168.1.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://user:pass@example.com/",
            "file:///etc/passwd",
        ] {
            assert!(
                validate_public_http_url(bad, &opts).is_err(),
                "expected SSRF block for {bad}"
            );
        }
        assert!(validate_public_http_url("https://example.com/path", &opts).is_ok());
    }
}
