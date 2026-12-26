use ipnetwork::IpNetwork;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EgressRule {
    pub id: i64,
    pub pattern: String, // exact host, *.wildcard, or CIDR
    pub enabled: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockEvent {
    pub ts: String,
    pub host: String,
    pub ip: String,
    pub reason: String,
}

#[derive(Clone, Default)]
pub struct EgressBlacklist {
    inner: Arc<RwLock<Inner>>,
}

#[derive(Default)]
struct Inner {
    enabled: bool,
    rules: Vec<EgressRule>,
    events: VecDeque<BlockEvent>,
}

impl EgressBlacklist {
    pub fn set_enabled(&self, enabled: bool) {
        if let Ok(mut g) = self.inner.write() {
            g.enabled = enabled;
        }
    }

    pub fn set_rules(&self, rules: Vec<EgressRule>) {
        if let Ok(mut g) = self.inner.write() {
            g.rules = rules;
        }
    }

    pub fn check(&self, host: &str, ip: Option<IpAddr>) -> Option<String> {
        let g = self.inner.read().ok()?;
        if !g.enabled {
            return None;
        }
        let h_lower = host.trim().to_ascii_lowercase();
        for rule in &g.rules {
            if !rule.enabled {
                continue;
            }
            let pat = rule.pattern.trim().to_ascii_lowercase();
            if let Ok(net) = pat.parse::<IpNetwork>()
                && let Some(addr) = ip
                && net.contains(addr)
            {
                return Some(format!("blocked by CIDR rule '{}': {}", rule.pattern, rule.reason));
            }
            if let Some(suffix) = pat.strip_prefix("*.") {
                if h_lower == suffix || h_lower.ends_with(&format!(".{suffix}")) {
                    return Some(format!("blocked by host rule '{}': {}", rule.pattern, rule.reason));
                }
            } else if !pat.is_empty() && h_lower == pat {
                return Some(format!("blocked by host rule '{}': {}", rule.pattern, rule.reason));
            }
        }
        None
    }

    pub fn record_event(&self, host: &str, ip: &str, reason: &str) {
        if let Ok(mut g) = self.inner.write() {
            if g.events.len() >= 500 {
                g.events.pop_front();
            }
            g.events.push_back(BlockEvent {
                ts: chrono::Utc::now().to_rfc3339(),
                host: host.to_string(),
                ip: ip.to_string(),
                reason: reason.to_string(),
            });
        }
    }

    pub fn events(&self) -> Vec<BlockEvent> {
        self.inner
            .read()
            .map(|g| g.events.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_events(&self) {
        if let Ok(mut g) = self.inner.write() {
            g.events.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_wildcard_and_cidr() {
        let bl = EgressBlacklist::default();
        bl.set_enabled(true);
        bl.set_rules(vec![
            EgressRule { id: 1, pattern: "*.gov".into(), enabled: true, reason: "restricted".into() },
            EgressRule { id: 2, pattern: "10.0.0.0/8".into(), enabled: true, reason: "internal".into() },
        ]);
        assert!(bl.check("portal.agency.gov", None).is_some());
        assert!(bl.check("example.com", Some("10.1.2.3".parse().unwrap())).is_some());
        assert!(bl.check("example.com", Some("93.184.216.34".parse().unwrap())).is_none());
    }
}
