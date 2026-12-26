use rand::Rng;
use reqwest::header::{HeaderMap, HeaderValue, USER_AGENT};

/// 20 representative desktop browser User-Agent strings matching ARTEX's HTTP identity pool.
pub const BROWSER_USER_AGENTS: &[&str] = &[
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:132.0) Gecko/20100101 Firefox/132.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 14.7; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 13_6_9) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.6 Safari/605.1.15",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 OPR/115.0.0.0",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36",
];

/// Returns a printable-ASCII validated User-Agent: uses override if valid,
/// otherwise randomly picks from `BROWSER_USER_AGENTS`.
pub fn resolve_user_agent(configured_override: Option<&str>) -> String {
    if let Some(raw) = configured_override {
        let trimmed = raw.trim();
        if is_valid_printable_ascii(trimmed) {
            return trimmed.to_string();
        }
    }
    if let Ok(env_ua) = std::env::var("ARTEX_HTTP_USER_AGENT") {
        let trimmed = env_ua.trim();
        if is_valid_printable_ascii(trimmed) {
            return trimmed.to_string();
        }
    }
    random_user_agent().to_string()
}

pub fn random_user_agent() -> &'static str {
    let idx = rand::rng().random_range(0..BROWSER_USER_AGENTS.len());
    BROWSER_USER_AGENTS[idx]
}

pub fn is_valid_printable_ascii(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && s.bytes().all(|b| (0x20..=0x7E).contains(&b))
}

/// Applies User-Agent to headers only if not already set (preserving explicit empty omission).
pub fn apply_if_absent(headers: &mut HeaderMap, override_ua: Option<&str>) {
    if headers.contains_key(USER_AGENT) {
        return;
    }
    let ua = resolve_user_agent(override_ua);
    if let Ok(val) = HeaderValue::from_str(&ua) {
        headers.insert(USER_AGENT, val);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_ascii_validation() {
        assert!(is_valid_printable_ascii("CustomAgent/1.0"));
        assert!(!is_valid_printable_ascii(""));
        assert!(!is_valid_printable_ascii("bad\r\nheader"));
        assert!(!is_valid_printable_ascii("中文"));
    }

    #[test]
    fn override_wins_and_pool_has_20_entries() {
        assert_eq!(BROWSER_USER_AGENTS.len(), 20);
        assert_eq!(resolve_user_agent(Some("  MyUA/2.0  ")), "MyUA/2.0");
        assert!(BROWSER_USER_AGENTS.contains(&resolve_user_agent(Some("\x00invalid")).as_str()));
    }
}
