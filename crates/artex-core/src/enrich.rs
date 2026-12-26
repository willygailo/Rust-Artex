use crate::http_identity;
use crate::llm_http::{HttpClientOptions, build_client};
use dashmap::DashMap;
use hickory_resolver::TokioAsyncResolver;
use hickory_resolver::config::{ResolverConfig, ResolverOpts};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsProbeResult {
    pub domain: String,
    pub ips: Vec<IpAddr>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteProbeResult {
    pub url: String,
    pub status_code: Option<i32>,
    pub content_length: Option<i64>,
    pub page_title: String,
    pub content_type: String,
}

#[derive(Debug, Clone)]
pub enum EnrichJob {
    Domain(String),
    Site(String),
}

pub struct EnrichEngine {
    tx: mpsc::Sender<EnrichJob>,
    cooldowns: Arc<DashMap<String, Instant>>,
    cooldown_window: Duration,
    resolver: TokioAsyncResolver,
}

impl EnrichEngine {
    pub fn new(
        proxy_url: Option<String>,
        cooldown_window: Duration,
        queue_cap: usize,
        ua_override: Option<String>,
    ) -> (Self, mpsc::Receiver<EnrichJob>) {
        let (tx, rx) = mpsc::channel(queue_cap.max(64));
        let resolver =
            TokioAsyncResolver::tokio(ResolverConfig::default(), ResolverOpts::default());
        let _ = (proxy_url, ua_override);
        (
            Self {
                tx,
                cooldowns: Arc::new(DashMap::new()),
                cooldown_window,
                resolver,
            },
            rx,
        )
    }

    pub fn enqueue(&self, job: EnrichJob) -> bool {
        let key = match &job {
            EnrichJob::Domain(d) => format!("dns:{d}"),
            EnrichJob::Site(u) => format!("http:{u}"),
        };
        if self.on_cooldown(&key) {
            return false;
        }
        self.cooldowns.insert(key, Instant::now());
        self.tx.try_send(job).is_ok()
    }

    fn on_cooldown(&self, key: &str) -> bool {
        self.cooldowns
            .get(key)
            .is_some_and(|t| t.elapsed() < self.cooldown_window)
    }

    pub async fn resolve_domain(&self, domain: &str) -> Option<DnsProbeResult> {
        let resp = self.resolver.lookup_ip(domain).await.ok()?;
        let ips: Vec<IpAddr> = resp.iter().collect();
        if ips.is_empty() {
            return None;
        }
        Some(DnsProbeResult {
            domain: domain.to_string(),
            ips,
        })
    }

    pub async fn probe_site(
        url: &str,
        proxy_url: Option<String>,
        ua_override: Option<&str>,
    ) -> Option<SiteProbeResult> {
        let ua = http_identity::resolve_user_agent(ua_override);
        let client = build_client(&HttpClientOptions {
            proxy_url,
            timeout: Duration::from_secs(12),
            connect_timeout: Duration::from_secs(8),
            accept_invalid_certs: true,
            user_agent: Some(ua),
            follow_redirects: true,
        })
        .ok()?;
        let resp = client.get(url).send().await.ok()?;
        let status_code = Some(i32::from(resp.status().as_u16()));
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = resp.bytes().await.ok()?;
        let content_length = Some(body.len() as i64);
        let page_title = extract_title(&String::from_utf8_lossy(&body));
        Some(SiteProbeResult {
            url: url.to_string(),
            status_code,
            content_length,
            page_title,
            content_type,
        })
    }
}

pub fn extract_title(html: &str) -> String {
    let re = regex::Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("valid regex");
    re.captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}
