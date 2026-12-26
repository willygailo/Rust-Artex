pub mod formats;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportFinding {
    pub id: i64,
    pub title: String,
    pub severity: String,
    pub vuln_type: String,
    pub status: String,
    pub target: String,
    pub summary: String,
    pub report_markdown: String,
    pub traffic_ids: Vec<String>,
    pub created_at: String,
}

pub fn severity_rank(s: &str) -> u8 {
    match s.to_ascii_lowercase().as_str() {
        "critical" => 4,
        "high" => 3,
        "medium" => 2,
        "low" => 1,
        _ => 0,
    }
}

pub fn sort_findings(mut items: Vec<ReportFinding>) -> Vec<ReportFinding> {
    items.sort_by(|a, b| {
        severity_rank(&b.severity)
            .cmp(&severity_rank(&a.severity))
            .then_with(|| b.id.cmp(&a.id))
    });
    items
}

pub fn finding_filename(f: &ReportFinding) -> String {
    let clean: String = f
        .title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(64)
        .collect();
    format!("{:04}_{}_{}.md", f.id, f.severity.to_ascii_lowercase(), clean)
}

pub fn single_finding_markdown(f: &ReportFinding) -> String {
    let mut out = format!(
        "# [{}] {}\n\n- **ID**: {}\n- **Severity**: {}\n- **Type**: {}\n- **Status**: {}\n- **Target**: {}\n- **Created**: {}\n\n",
        f.severity.to_ascii_uppercase(),
        f.title,
        f.id,
        f.severity,
        f.vuln_type,
        f.status,
        f.target,
        f.created_at
    );
    if !f.summary.trim().is_empty() {
        out.push_str("## Summary\n\n");
        out.push_str(f.summary.trim());
        out.push_str("\n\n");
    }
    if !f.report_markdown.trim().is_empty() {
        out.push_str("## Details\n\n");
        out.push_str(f.report_markdown.trim());
        out.push_str("\n\n");
    }
    if !f.traffic_ids.is_empty() {
        out.push_str("## Bound Traffic Evidence\n\n");
        for id in &f.traffic_ids {
            out.push_str(&format!("- `{id}`\n"));
        }
        out.push('\n');
    }
    out
}

pub fn findings_markdown(title: &str, items: Vec<ReportFinding>) -> String {
    let sorted = sort_findings(items);
    let mut out = format!(
        "# {title}\n\nGenerated: {}\nTotal findings: {}\n\n---\n\n",
        chrono::Utc::now().to_rfc3339(),
        sorted.len()
    );
    for f in &sorted {
        out.push_str(&single_finding_markdown(f));
        out.push_str("---\n\n");
    }
    out
}

pub fn findings_csv(items: Vec<ReportFinding>) -> String {
    let sorted = sort_findings(items);
    let mut out = String::from("id,severity,type,status,title,target,traffic_ids,created_at\n");
    for f in sorted {
        let fields = [
            f.id.to_string(),
            f.severity,
            f.vuln_type,
            f.status,
            f.title,
            f.target,
            f.traffic_ids.join(";"),
            f.created_at,
        ];
        let escaped: Vec<String> = fields.into_iter().map(|v| csv_escape(&v)).collect();
        out.push_str(&escaped.join(","));
        out.push('\n');
    }
    out
}

fn csv_escape(s: &str) -> String {
    // Neutralize formula injection & quote properly
    let safe = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if safe.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_by_severity_and_escapes_csv() {
        let items = vec![
            ReportFinding {
                id: 1,
                title: "Low note".into(),
                severity: "low".into(),
                vuln_type: "info".into(),
                status: "open".into(),
                target: "http://a".into(),
                summary: "".into(),
                report_markdown: "".into(),
                traffic_ids: vec![],
                created_at: "2026-01-01".into(),
            },
            ReportFinding {
                id: 2,
                title: "=SUM(1,2)".into(),
                severity: "critical".into(),
                vuln_type: "sqli".into(),
                status: "open".into(),
                target: "http://b".into(),
                summary: "desc".into(),
                report_markdown: "poc".into(),
                traffic_ids: vec!["tx-1".into()],
                created_at: "2026-01-02".into(),
            },
        ];
        let csv = findings_csv(items.clone());
        assert!(csv.contains("\"'=SUM(1,2)\""));
        let md = findings_markdown("Report", items);
        assert!(md.find("CRITICAL").unwrap() < md.find("LOW").unwrap());
    }
}
