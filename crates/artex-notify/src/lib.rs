use artex_core::error::{AppError, AppResult};
use async_trait::async_trait;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::time::Duration;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotifyEvent {
    pub event_type: String,
    pub severity: Option<String>,
    pub task_id: Option<i64>,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelConfig {
    pub kind: String, // dingtalk | feishu | wecom | telegram | webhook | email
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub event_filter: Vec<String>,
    pub min_severity: Option<String>,
}

#[async_trait]
pub trait NotifyChannel: Send + Sync {
    fn kind(&self) -> &'static str;
    async fn send(&self, event: &NotifyEvent) -> AppResult<()>;
}

pub fn event_matches_filter(ch: &ChannelConfig, ev: &NotifyEvent) -> bool {
    if !ch.enabled {
        return false;
    }
    if !ch.event_filter.is_empty() && !ch.event_filter.iter().any(|e| e == "*" || e == &ev.event_type) {
        return false;
    }
    if let (Some(min_s), Some(ev_s)) = (ch.min_severity.as_deref(), ev.severity.as_deref()) {
        return sev_rank(ev_s) >= sev_rank(min_s);
    }
    true
}

fn sev_rank(s: &str) -> u8 {
    match s.to_ascii_lowercase().as_str() {
        "critical" => 4,
        "high" => 3,
        "medium" => 2,
        "low" => 1,
        _ => 0,
    }
}

pub fn mask_secret_fields(mut cfg: Value) -> Value {
    if let Some(obj) = cfg.as_object_mut() {
        for key in ["secret", "token", "bot_token", "password", "auth_header", "webhook_secret"] {
            if let Some(v) = obj.get_mut(key)
                && let Some(s) = v.as_str()
                && !s.is_empty()
            {
                *v = json!(artex_core::config::redact_secret(s));
            }
        }
    }
    cfg
}

pub fn render_markdown(ev: &NotifyEvent) -> String {
    let mut out = format!("### {}\n\n{}\n", ev.title, ev.summary);
    if let Some(ref s) = ev.severity {
        out.push_str(&format!("\n- **Severity**: {s}"));
    }
    if let Some(tid) = ev.task_id {
        out.push_str(&format!("\n- **Task**: #{tid}"));
    }
    for (k, v) in &ev.fields {
        out.push_str(&format!("\n- **{k}**: {v}"));
    }
    out.push_str(&format!("\n- **Time**: {}\n", ev.timestamp));
    out
}

pub fn render_safe_html(ev: &NotifyEvent) -> String {
    let md = render_markdown(ev)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\n', "<br/>\n");
    ammonia::clean(&format!("<div>{md}</div>"))
}

pub fn hmac_sign_base64(secret: &str, payload: &str) -> AppResult<String> {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| AppError::Internal(format!("hmac init failed: {e}")))?;
    mac.update(payload.as_bytes());
    Ok(base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes()))
}

pub async fn dispatch(ch: &ChannelConfig, ev: &NotifyEvent) -> AppResult<()> {
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let md = render_markdown(ev);

    match ch.kind.as_str() {
        "dingtalk" => {
            let webhook = req_str(&ch.config, "webhook")?;
            let mut url = webhook.to_string();
            if let Some(secret) = ch.config.get("secret").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                let ts = chrono::Utc::now().timestamp_millis();
                let sign = hmac_sign_base64(secret, &format!("{ts}\n{secret}"))?;
                let sep = if url.contains('?') { '&' } else { '?' };
                url = format!("{url}{sep}timestamp={ts}&sign={}", url_encode_simple(&sign));
            }
            let body = json!({
                "msgtype": "markdown",
                "markdown": { "title": ev.title, "text": md }
            });
            post_json(&client, &url, &body).await
        }
        "feishu" => {
            let webhook = req_str(&ch.config, "webhook")?;
            let mut body = json!({
                "msg_type": "text",
                "content": { "text": format!("{}\n{}", ev.title, ev.summary) }
            });
            if let Some(secret) = ch.config.get("secret").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                let ts = chrono::Utc::now().timestamp().to_string();
                let key = format!("{ts}\n{secret}");
                let sign = hmac_sign_base64(&key, "")?;
                body["timestamp"] = json!(ts);
                body["sign"] = json!(sign);
            }
            post_json(&client, webhook, &body).await
        }
        "wecom" => {
            let webhook = req_str(&ch.config, "webhook")?;
            let body = json!({
                "msgtype": "markdown",
                "markdown": { "content": md }
            });
            post_json(&client, webhook, &body).await
        }
        "telegram" => {
            let token = req_str(&ch.config, "bot_token")?;
            let chat_id = req_str(&ch.config, "chat_id")?;
            let url = format!("https://api.telegram.org/bot{token}/sendMessage");
            let body = json!({
                "chat_id": chat_id,
                "text": format!("{}\n\n{}", ev.title, ev.summary),
                "disable_web_page_preview": true
            });
            post_json(&client, &url, &body).await
        }
        "webhook" => {
            let url = req_str(&ch.config, "url")?;
            let mut req = client.post(url).json(ev);
            if let Some(auth) = ch.config.get("auth_header").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                req = req.header("Authorization", auth);
            }
            let resp = req.send().await?;
            if !resp.status().is_success() {
                return Err(AppError::Internal(format!("webhook HTTP {}", resp.status())));
            }
            Ok(())
        }
        "email" => send_email(&ch.config, ev).await,
        other => Err(AppError::BadRequest(format!("unsupported notify channel '{other}'"))),
    }
}

async fn send_email(cfg: &Value, ev: &NotifyEvent) -> AppResult<()> {
    use lettre::message::{Mailbox, header::ContentType};
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

    let host = req_str(cfg, "smtp_host")?;
    let port = cfg.get("smtp_port").and_then(|v| v.as_u64()).unwrap_or(587) as u16;
    let from: Mailbox = req_str(cfg, "from")?
        .parse()
        .map_err(|e| AppError::BadRequest(format!("invalid from address: {e}")))?;
    let to: Mailbox = req_str(cfg, "to")?
        .parse()
        .map_err(|e| AppError::BadRequest(format!("invalid to address: {e}")))?;
    let email = Message::builder()
        .from(from)
        .to(to)
        .subject(&ev.title)
        .header(ContentType::TEXT_HTML)
        .body(render_safe_html(ev))
        .map_err(|e| AppError::Internal(format!("email build failed: {e}")))?;

    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)
        .map_err(|e| AppError::Internal(format!("smtp relay failed: {e}")))?
        .port(port);
    if let (Some(u), Some(p)) = (
        cfg.get("username").and_then(|v| v.as_str()).filter(|s| !s.is_empty()),
        cfg.get("password").and_then(|v| v.as_str()),
    ) {
        builder = builder.credentials(Credentials::new(u.to_string(), p.to_string()));
    }
    builder
        .build()
        .send(email)
        .await
        .map_err(|e| AppError::Internal(format!("smtp send failed: {e}")))?;
    Ok(())
}

async fn post_json(client: &Client, url: &str, body: &Value) -> AppResult<()> {
    let resp = client.post(url).json(body).send().await?;
    if !resp.status().is_success() {
        return Err(AppError::Internal(format!("notify HTTP {}", resp.status())));
    }
    Ok(())
}

fn req_str<'a>(cfg: &'a Value, key: &str) -> AppResult<&'a str> {
    cfg.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest(format!("missing notify field '{key}'")))
}

fn url_encode_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_and_mask_secrets() {
        let ch = ChannelConfig {
            kind: "dingtalk".into(),
            name: "ops".into(),
            enabled: true,
            config: json!({ "webhook": "https://x", "secret": "SEC123456789" }),
            event_filter: vec!["finding.created".into()],
            min_severity: Some("high".into()),
        };
        let ev_hi = NotifyEvent {
            event_type: "finding.created".into(),
            severity: Some("critical".into()),
            task_id: Some(7),
            title: "SQLi".into(),
            summary: "found".into(),
            fields: BTreeMap::new(),
            timestamp: "2026-01-01".into(),
        };
        let ev_lo = NotifyEvent {
            severity: Some("low".into()),
            ..ev_hi.clone()
        };
        assert!(event_matches_filter(&ch, &ev_hi));
        assert!(!event_matches_filter(&ch, &ev_lo));
        let masked = mask_secret_fields(ch.config);
        assert_eq!(masked["secret"], "SE***89");
    }
}
