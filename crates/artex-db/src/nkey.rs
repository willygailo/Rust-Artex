use psl::Psl;

/// Normalizes an entity name (company, label, keyword) into a canonical lookup key.
pub fn normalize_key(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Normalizes a hostname/domain (lowercase, trims whitespace & trailing dot).
pub fn normalize_domain(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    while s.ends_with('.') {
        s.pop();
    }
    if let Some(rest) = s.strip_prefix("*.") {
        s = rest.to_string();
    }
    s
}

/// Extracts eTLD+1 root domain using the Public Suffix List (matching `publicsuffix-go`).
pub fn extract_root_domain(host: &str) -> Option<String> {
    let clean = normalize_domain(host);
    if clean.is_empty() || clean.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    let domain = psl::List.domain(clean.as_bytes())?;
    let s = std::str::from_utf8(domain.as_bytes()).ok()?;
    Some(s.to_string())
}

/// Normalizes a URL for endpoint/service deduplication (strips fragment, default ports).
pub fn normalize_url(raw: &str) -> Option<String> {
    let mut u = url::Url::parse(raw.trim()).ok()?;
    u.set_fragment(None);
    if let Some(host) = u.host_str().map(|h| h.to_ascii_lowercase()) {
        let _ = u.set_host(Some(&host));
    }
    Some(u.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_domain_extraction() {
        assert_eq!(
            extract_root_domain("api.sub.example.com."),
            Some("example.com".into())
        );
        assert_eq!(
            extract_root_domain("a.b.example.co.uk"),
            Some("example.co.uk".into())
        );
        assert_eq!(extract_root_domain("127.0.0.1"), None);
    }

    #[test]
    fn nkey_normalizes_whitespace_and_case() {
        assert_eq!(normalize_key("  Acme   Corp  "), "acme corp");
    }
}
