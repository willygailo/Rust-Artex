use crate::{ReportFinding, sort_findings};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Maps finding severity to SARIF 2.1.0 result level.
pub fn sarif_level(severity: &str) -> &'static str {
    match severity.to_ascii_lowercase().as_str() {
        "critical" | "high" => "error",
        "medium" => "warning",
        "low" | "info" => "note",
        _ => "note",
    }
}

/// Computes severity breakdown counts for summary headers and JSON exports.
pub fn severity_breakdown(items: &[ReportFinding]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for key in ["critical", "high", "medium", "low", "info"] {
        counts.insert(key.to_string(), 0usize);
    }
    for f in items {
        let k = match f.severity.to_ascii_lowercase().as_str() {
            "critical" => "critical",
            "high" => "high",
            "medium" => "medium",
            "low" => "low",
            _ => "info",
        };
        *counts.entry(k.to_string()).or_default() += 1;
    }
    counts
}

/// Exports findings as structured JSON with severity breakdown and metadata.
pub fn findings_json(title: &str, items: Vec<ReportFinding>) -> String {
    let sorted = sort_findings(items);
    let breakdown = severity_breakdown(&sorted);
    let doc = json!({
        "title": title,
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "total": sorted.len(),
        "severity_breakdown": breakdown,
        "findings": sorted,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into())
}

/// Exports findings as a valid SARIF 2.1.0 document for CI/CD and security dashboards.
pub fn findings_sarif(title: &str, items: Vec<ReportFinding>) -> String {
    let sorted = sort_findings(items);
    let mut rule_index = BTreeMap::<String, usize>::new();
    let mut rules = Vec::<Value>::new();
    let mut results = Vec::<Value>::new();

    for f in &sorted {
        let rule_id = if f.vuln_type.trim().is_empty() {
            "artex.generic".to_string()
        } else {
            format!("artex.{}", sanitize_rule_id(&f.vuln_type))
        };
        let ridx = if let Some(&idx) = rule_index.get(&rule_id) {
            idx
        } else {
            let idx = rules.len();
            rule_index.insert(rule_id.clone(), idx);
            rules.push(json!({
                "id": rule_id,
                "name": if f.vuln_type.is_empty() { "SecurityFinding" } else { &f.vuln_type },
                "shortDescription": { "text": f.title },
                "defaultConfiguration": { "level": sarif_level(&f.severity) }
            }));
            idx
        };

        let uri = if f.target.trim().is_empty() {
            format!("finding://{}", f.id)
        } else {
            f.target.clone()
        };
        results.push(json!({
            "ruleId": rule_id,
            "ruleIndex": ridx,
            "level": sarif_level(&f.severity),
            "message": { "text": format!("[{}] {}: {}", f.severity.to_ascii_uppercase(), f.title, f.summary) },
            "locations": [{
                "physicalLocation": {
                    "artifactLocation": { "uri": uri }
                }
            }],
            "partialFingerprints": {
                "artexFindingId": f.id.to_string()
            },
            "properties": {
                "severity": f.severity,
                "status": f.status,
                "traffic_ids": f.traffic_ids,
                "created_at": f.created_at
            }
        }));
    }

    let sarif = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "Rust-Artex",
                    "informationUri": "https://github.com/willygailo/Rust-Artex",
                    "semanticVersion": env!("CARGO_PKG_VERSION"),
                    "rules": rules
                }
            },
            "invocations": [{
                "executionSuccessful": true,
                "endTimeUtc": chrono::Utc::now().to_rfc3339()
            }],
            "properties": { "title": title },
            "results": results
        }]
    });
    serde_json::to_string_pretty(&sarif).unwrap_or_else(|_| "{}".into())
}

/// Exports findings as a self-contained HTML report with all untrusted strings escaped
/// and sanitized via `ammonia` (zero external network fetches or scripts).
pub fn findings_html(title: &str, items: Vec<ReportFinding>) -> String {
    let sorted = sort_findings(items);
    let counts = severity_breakdown(&sorted);
    let safe_title = html_escape(title);
    let generated = html_escape(&chrono::Utc::now().to_rfc3339());

    let mut body = String::new();
    body.push_str(&format!(
        "<h1>{safe_title}</h1><p class=\"meta\">Generated: {generated} | Total: {} | Critical: {} | High: {} | Medium: {} | Low: {} | Info: {}</p>",
        sorted.len(),
        counts["critical"],
        counts["high"],
        counts["medium"],
        counts["low"],
        counts["info"],
    ));

    for f in &sorted {
        let sev_cls = match f.severity.to_ascii_lowercase().as_str() {
            "critical" => "critical",
            "high" => "high",
            "medium" => "medium",
            "low" => "low",
            _ => "info",
        };
        let sanitized_summary = ammonia::clean(&html_escape(&f.summary));
        let sanitized_details = ammonia::clean(&html_escape(&f.report_markdown));
        body.push_str(&format!(
            "<section class=\"finding {sev_cls}\"><h2><span class=\"badge {sev_cls}\">{}</span> {}</h2><p><strong>ID:</strong> {} &middot; <strong>Type:</strong> {} &middot; <strong>Status:</strong> {} &middot; <strong>Target:</strong> {}</p>",
            html_escape(&f.severity.to_ascii_uppercase()),
            html_escape(&f.title),
            f.id,
            html_escape(&f.vuln_type),
            html_escape(&f.status),
            html_escape(&f.target),
        ));
        if !sanitized_summary.trim().is_empty() {
            body.push_str(&format!("<h3>Summary</h3><p>{sanitized_summary}</p>"));
        }
        if !sanitized_details.trim().is_empty() {
            body.push_str(&format!("<h3>Details</h3><pre>{sanitized_details}</pre>"));
        }
        body.push_str("</section>");
    }

    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>{safe_title}</title><style>body{{font-family:system-ui,-apple-system,sans-serif;max-width:960px;margin:2rem auto;padding:0 1rem;color:#111;background:#fafafa}}.meta{{color:#555;font-size:.9rem}}.finding{{background:#fff;border:1px solid #ddd;border-left:4px solid #666;border-radius:6px;padding:1rem 1.25rem;margin:1rem 0}}.finding.critical{{border-left-color:#b91c1c}}.finding.high{{border-left-color:#ea580c}}.finding.medium{{border-left-color:#ca8a04}}.finding.low{{border-left-color:#2563eb}}.badge{{display:inline-block;padding:.15rem .5rem;border-radius:4px;font-size:.75rem;color:#fff;background:#555}}.badge.critical{{background:#b91c1c}}.badge.high{{background:#ea580c}}.badge.medium{{background:#ca8a04}}.badge.low{{background:#2563eb}}pre{{white-space:pre-wrap;background:#f4f4f5;padding:.75rem;border-radius:4px}}</style></head><body>{body}</body></html>"
    )
}

fn sanitize_rule_id(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<ReportFinding> {
        vec![
            ReportFinding {
                id: 1,
                title: "XSS <script>alert(1)</script>".into(),
                severity: "high".into(),
                vuln_type: "reflected-xss".into(),
                status: "confirmed".into(),
                target: "https://lab.local/search".into(),
                summary: "<img src=x onerror=alert(1)>".into(),
                report_markdown: "PoC payload".into(),
                traffic_ids: vec!["tx-1".into()],
                created_at: "2026-12-26T00:00:00Z".into(),
            },
            ReportFinding {
                id: 2,
                title: "Info header".into(),
                severity: "info".into(),
                vuln_type: "headers".into(),
                status: "pending".into(),
                target: "https://lab.local".into(),
                summary: "Server banner".into(),
                report_markdown: "".into(),
                traffic_ids: vec![],
                created_at: "2026-12-26T00:00:01Z".into(),
            },
        ]
    }

    #[test]
    fn generates_sarif_json_and_sanitized_html() {
        let sarif_str = findings_sarif("Audit", sample());
        let sarif: Value = serde_json::from_str(&sarif_str).expect("sarif json");
        assert_eq!(sarif["version"], "2.1.0");
        assert_eq!(sarif["runs"][0]["results"].as_array().unwrap().len(), 2);
        assert_eq!(sarif["runs"][0]["results"][0]["level"], "error");

        let json_str = findings_json("Audit", sample());
        let doc: Value = serde_json::from_str(&json_str).expect("json");
        assert_eq!(doc["total"], 2);
        assert_eq!(doc["severity_breakdown"]["high"], 1);
        assert_eq!(doc["severity_breakdown"]["info"], 1);

        let html = findings_html("Audit <test>", sample());
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<img src=x"));
        assert!(html.contains("&lt;script&gt;"));
    }
}
