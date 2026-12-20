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
    match (parsed.username(), parsed.password()) {
        ("", None) => {}
        _ => return Err("Remove the username and password from the destination URL.".into()),
    }
    let host = normalized_host(&parsed)?;
    if options.allow_private_or_loopback || is_host_explicitly_allowed(&host, options) {
        return Ok(parsed);
    }
    let local = host == "localhost"
        || [".internal", ".local", ".localhost"]
            .iter()
            .any(|suffix| host.ends_with(suffix));
    if local {
        return Err(format!(
            "Local/internal hostname \"{host}\" blocked by SSRF policy"
        ));
    }
    match host.parse::<IpAddr>() {
        Ok(ip) if is_strict_blocked_ip(ip) => Err(format!(
            "Private, loopback, or metadata IP \"{host}\" blocked by SSRF policy"
        )),
        Err(_) if !host.contains('.') => Err(format!(
            "Single-label hostname \"{host}\" blocked by SSRF policy"
        )),
        _ => Ok(parsed),
    }
}

fn normalized_host(url: &Url) -> Result<String, String> {
    url.host_str()
        .map(|s| {
            s.trim_start_matches('[')
                .trim_end_matches(']')
                .to_ascii_lowercase()
        })
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing hostname".into())
}

pub use resolution::checked_endpoint as validate_public_http_url_with_dns;

mod resolution {
    use super::{
        IpAddr, SsrfValidationOptions, Url, is_strict_blocked_ip, validate_public_http_url,
    };
    use std::net::SocketAddr;

    fn check_answers(
        host: &str,
        answers: &[SocketAddr],
        allow_private: bool,
    ) -> Result<(), String> {
        if answers.is_empty() {
            return Err(format!("DNS returned no addresses for {host}"));
        }
        if !allow_private
            && let Some(ip) = answers
                .iter()
                .map(SocketAddr::ip)
                .find(|ip| is_strict_blocked_ip(*ip))
        {
            return Err(format!(
                "DNS resolved host \"{host}\" to blocked private/loopback/metadata IP {ip}"
            ));
        }
        Ok(())
    }

    /// Check numeric destinations and the entire resolved set, even for listed hosts.
    pub async fn checked_endpoint(
        raw_url: &str,
        opts: &SsrfValidationOptions,
    ) -> Result<(Url, Vec<SocketAddr>), String> {
        let url = validate_public_http_url(raw_url, opts)?;
        let host = url
            .host_str()
            .ok_or("URL missing host")?
            .trim_matches(['[', ']']);
        let port = url.port_or_known_default().ok_or("URL missing port")?;
        let addresses = match host.parse::<IpAddr>() {
            Ok(ip) if !opts.allow_private_or_loopback && is_strict_blocked_ip(ip) => {
                return Err(format!("Blocked IP address: {ip}"));
            }
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) => {
                let resolved: Vec<_> = tokio::net::lookup_host((host, port))
                    .await
                    .map_err(|error| format!("DNS resolution failed for {host}: {error}"))?
                    .collect();
                check_answers(host, &resolved, opts.allow_private_or_loopback)?;
                resolved
            }
        };
        Ok((url, addresses))
    }

    #[cfg(test)]
    mod address_contract {
        use super::super::validate_public_http_url_with_dns;
        use super::*;
        #[test]
        fn rejects_empty_and_mixed_answers() {
            let public = "8.8.8.8:443".parse().unwrap();
            let local = "[::1]:443".parse().unwrap();
            assert!(check_answers("test", &[], true).is_err());
            assert!(check_answers("test", &[public], false).is_ok());
            for pair in [[public, local], [local, public]] {
                assert!(check_answers("test", &pair, false).is_err());
                assert!(check_answers("test", &pair, true).is_ok());
            }
        }
        #[tokio::test]
        async fn listed_literal_still_requires_private_opt_in() {
            let mut opts = SsrfValidationOptions {
                allowed_hosts: vec!["127.0.0.1".into()],
                ..Default::default()
            };
            let url = "https://127.0.0.1";
            assert!(validate_public_http_url(url, &opts).is_ok());
            assert!(validate_public_http_url_with_dns(url, &opts).await.is_err());
            opts.allow_private_or_loopback = true;
            assert_eq!(
                validate_public_http_url_with_dns(url, &opts)
                    .await
                    .unwrap()
                    .1[0]
                    .port(),
                443
            );
            assert!(validate_public_http_url("https://a:b@127.0.0.1", &opts).is_err());
        }
    }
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
