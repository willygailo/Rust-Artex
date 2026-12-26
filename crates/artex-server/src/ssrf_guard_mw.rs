use artex_traffic::ssrf_guard::{SsrfPolicy, validate_target_ip};
use hickory_resolver::TokioAsyncResolver;
use hickory_resolver::config::{ResolverConfig, ResolverOpts};
use std::net::IpAddr;
use url::Url;

/// Checks whether a target URL is permitted by `SsrfPolicy`.
/// Blocks loopback, link-local/metadata, unspecified, multicast, and (unless opted in) RFC1918 targets.
pub async fn validate_outbound_url(raw_url: &str, allow_private_targets: bool) -> Result<Url, String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("invalid URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => return Err(format!("unsupported URL scheme '{other}'")),
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL missing host".to_string())?;
    let policy = SsrfPolicy {
        allow_private_lan: allow_private_targets,
        block_loopback: !allow_private_targets,
        block_link_local: true,
    };

    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        validate_target_ip(ip, policy).map_err(|r| format!("target IP {ip} blocked: {r}"))?;
        return Ok(parsed);
    }

    let host_lower = host.to_ascii_lowercase();
    if !allow_private_targets
        && (host_lower == "localhost"
            || host_lower.ends_with(".localhost")
            || host_lower == "metadata.google.internal")
    {
        return Err(format!("target host '{host}' blocked by SSRF policy"));
    }

    let resolver = TokioAsyncResolver::tokio(ResolverConfig::default(), ResolverOpts::default());
    if let Ok(lookup) = resolver.lookup_ip(host).await {
        for ip in lookup.iter() {
            validate_target_ip(ip, policy)
                .map_err(|r| format!("resolved IP {ip} for '{host}' blocked: {r}"))?;
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn blocks_metadata_and_loopback_unless_opted_in() {
        assert!(validate_outbound_url("http://169.254.169.254/latest/meta-data/", false).await.is_err());
        assert!(validate_outbound_url("http://127.0.0.1:8080/admin", false).await.is_err());
        assert!(validate_outbound_url("http://10.0.0.1/internal", false).await.is_err());
        assert!(validate_outbound_url("file:///etc/passwd", false).await.is_err());
        assert!(validate_outbound_url("http://127.0.0.1:8080/lab", true).await.is_ok());
        // Link-local metadata stays blocked even with allow_private_targets=true
        assert!(validate_outbound_url("http://169.254.169.254/latest/meta-data/", true).await.is_err());
    }
}
