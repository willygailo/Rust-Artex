use std::sync::atomic::{AtomicU64, Ordering};

/// Lightweight lock-free Prometheus exposition registry (zero external crates).
#[derive(Default)]
pub struct MetricsRegistry {
    pub http_requests_total: AtomicU64,
    pub http_errors_total: AtomicU64,
    pub rate_limit_rejections_total: AtomicU64,
    pub ssrf_blocks_total: AtomicU64,
    pub mcp_calls_total: AtomicU64,
    pub repeater_v2_requests_total: AtomicU64,
}

impl MetricsRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn render_prometheus(
        &self,
        uptime_s: i64,
        active_engines: usize,
        llm_calls: u64,
        llm_input_tokens: i64,
        llm_output_tokens: i64,
        traffic_exchanges: i64,
    ) -> String {
        let mut out = String::with_capacity(1024);
        push_metric(&mut out, "artex_uptime_seconds", "gauge", "Server uptime in seconds", uptime_s.max(0) as u64);
        push_metric(&mut out, "artex_http_requests_total", "counter", "Total HTTP requests observed", self.http_requests_total.load(Ordering::Relaxed));
        push_metric(&mut out, "artex_http_errors_total", "counter", "Total HTTP 5xx responses", self.http_errors_total.load(Ordering::Relaxed));
        push_metric(&mut out, "artex_rate_limit_rejections_total", "counter", "Total requests rejected with HTTP 429", self.rate_limit_rejections_total.load(Ordering::Relaxed));
        push_metric(&mut out, "artex_ssrf_blocks_total", "counter", "Total outbound requests blocked by SSRF policy", self.ssrf_blocks_total.load(Ordering::Relaxed));
        push_metric(&mut out, "artex_mcp_calls_total", "counter", "Total MCP JSON-RPC calls", self.mcp_calls_total.load(Ordering::Relaxed));
        push_metric(&mut out, "artex_repeater_v2_requests_total", "counter", "Total Repeater v2 requests", self.repeater_v2_requests_total.load(Ordering::Relaxed));
        push_metric(&mut out, "artex_active_engines", "gauge", "Active task engine loops", active_engines as u64);
        push_metric(&mut out, "artex_llm_calls_total", "counter", "Recorded LLM invocations", llm_calls);
        push_metric(&mut out, "artex_llm_input_tokens_total", "counter", "Recorded LLM input tokens", llm_input_tokens.max(0) as u64);
        push_metric(&mut out, "artex_llm_output_tokens_total", "counter", "Recorded LLM output tokens", llm_output_tokens.max(0) as u64);
        push_metric(&mut out, "artex_traffic_exchanges_total", "gauge", "Stored SQLite HTTP exchanges", traffic_exchanges.max(0) as u64);
        out
    }
}

fn push_metric(out: &mut String, name: &str, kind: &str, help: &str, val: u64) {
    out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} {kind}\n{name} {val}\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_prometheus_text_format() {
        let reg = MetricsRegistry::new();
        reg.http_requests_total.fetch_add(12, Ordering::Relaxed);
        reg.ssrf_blocks_total.fetch_add(3, Ordering::Relaxed);
        let text = reg.render_prometheus(90, 2, 5, 100, 50, 7);
        assert!(text.contains("# TYPE artex_http_requests_total counter"));
        assert!(text.contains("artex_http_requests_total 12"));
        assert!(text.contains("artex_ssrf_blocks_total 3"));
        assert!(text.contains("artex_active_engines 2"));
    }
}
