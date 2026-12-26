use crate::nkey::normalize_domain;
use artex_core::types::ScopeRule;
use ipnetwork::IpNetwork;
use std::net::IpAddr;

/// Checks whether a host/IP/keyword candidate matches a list of scope rules.
pub fn matches_any_scope(
    rules: &[ScopeRule],
    domain: Option<&str>,
    ip: Option<&str>,
    text: Option<&str>,
) -> bool {
    rules.iter().any(|r| matches_scope(r, domain, ip, text))
}

pub fn matches_scope(
    rule: &ScopeRule,
    domain: Option<&str>,
    ip: Option<&str>,
    text: Option<&str>,
) -> bool {
    match rule.kind.as_str() {
        "domain" => {
            let (Some(pat), Some(cand)) = (rule.domain.as_deref(), domain) else {
                return false;
            };
            domain_matches(pat, cand)
        }
        "ip" | "cidr" => {
            let (Some(net_str), Some(ip_str)) = (rule.net.as_deref(), ip) else {
                return false;
            };
            let Ok(addr) = ip_str.trim().parse::<IpAddr>() else {
                return false;
            };
            if let Ok(net) = net_str.trim().parse::<IpNetwork>() {
                return net.contains(addr);
            }
            net_str.trim().parse::<IpAddr>().is_ok_and(|p| p == addr)
        }
        "keyword" => {
            let (Some(kw), Some(txt)) = (rule.keyword.as_deref(), text) else {
                return false;
            };
            let kw_l = kw.trim().to_lowercase();
            !kw_l.is_empty() && txt.to_lowercase().contains(&kw_l)
        }
        "icp" => {
            let (Some(icp), Some(txt)) = (rule.icp.as_deref(), text) else {
                return false;
            };
            let norm = icp.trim().to_lowercase();
            !norm.is_empty() && txt.to_lowercase().contains(&norm)
        }
        _ => false,
    }
}

pub fn domain_matches(pattern: &str, candidate: &str) -> bool {
    let p = normalize_domain(pattern);
    let c = normalize_domain(candidate);
    if p.is_empty() || c.is_empty() {
        return false;
    }
    c == p || c.ends_with(&format!(".{p}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_and_cidr_scope_match() {
        assert!(domain_matches("example.com", "sub.api.example.com"));
        assert!(!domain_matches("example.com", "notexample.com"));
        let r = ScopeRule {
            kind: "cidr".into(),
            domain: None,
            net: Some("10.20.0.0/16".into()),
            icp: None,
            keyword: None,
        };
        assert!(matches_scope(&r, None, Some("10.20.3.4"), None));
        assert!(!matches_scope(&r, None, Some("10.21.0.1"), None));
    }
}
