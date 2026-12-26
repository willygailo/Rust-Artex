use crate::error::{AppError, AppResult};
use crate::http_identity;
use crate::llm_http::{HttpClientOptions, build_client};
use chardetng::EncodingDetector;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchResult {
    pub url: String,
    pub final_url: String,
    pub status: u16,
    pub content_type: String,
    pub title: String,
    pub body_markdown: String,
    pub forms: Vec<FormRecon>,
    pub links: Vec<String>,
    pub scripts: Vec<String>,
    pub truncated: bool,
    pub used_direct_fallback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormRecon {
    pub action: String,
    pub method: String,
    pub inputs: Vec<String>,
}

pub struct WebFetcher {
    proxy_url: Option<String>,
    timeout: Duration,
    max_chars: usize,
    accept_invalid_certs: bool,
    ua_override: Option<String>,
}

impl WebFetcher {
    pub fn new(
        proxy_url: Option<String>,
        timeout: Duration,
        max_chars: usize,
        accept_invalid_certs: bool,
        ua_override: Option<String>,
    ) -> Self {
        Self {
            proxy_url,
            timeout,
            max_chars: if max_chars == 0 { 40_000 } else { max_chars },
            accept_invalid_certs,
            ua_override,
        }
    }

    pub async fn fetch(&self, url: &str) -> AppResult<FetchResult> {
        let ua = http_identity::resolve_user_agent(self.ua_override.as_deref());
        let (resp, fallback) = match self.send_once(url, self.proxy_url.clone(), &ua).await {
            Ok(r) => (r, false),
            Err(e) if self.proxy_url.is_some() && is_proxy_likely_err(&e.to_string()) => {
                // Reuse the exact same UA across proxy-failure direct retry
                let r = self.send_once(url, None, &ua).await?;
                (r, true)
            }
            Err(e) => return Err(e),
        };

        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        let bytes = resp.bytes().await?;
        let text = decode_response_bytes(&bytes, &content_type);
        let is_html = content_type.contains("html") || text.trim_start().starts_with('<');

        if is_html {
            let (title, md, forms, links, scripts) = extract_recon(&text);
            let (body_markdown, truncated) = truncate_chars(&md, self.max_chars);
            Ok(FetchResult {
                url: url.to_string(),
                final_url,
                status,
                content_type,
                title,
                body_markdown,
                forms,
                links,
                scripts,
                truncated,
                used_direct_fallback: fallback,
            })
        } else {
            let (body_markdown, truncated) = truncate_chars(&text, self.max_chars);
            Ok(FetchResult {
                url: url.to_string(),
                final_url,
                status,
                content_type,
                title: String::new(),
                body_markdown,
                forms: Vec::new(),
                links: Vec::new(),
                scripts: Vec::new(),
                truncated,
                used_direct_fallback: fallback,
            })
        }
    }

    async fn send_once(
        &self,
        url: &str,
        proxy_url: Option<String>,
        ua: &str,
    ) -> AppResult<reqwest::Response> {
        let client = build_client(&HttpClientOptions {
            proxy_url,
            timeout: self.timeout,
            connect_timeout: Duration::from_secs(15),
            accept_invalid_certs: self.accept_invalid_certs,
            user_agent: Some(ua.to_string()),
            follow_redirects: true,
        })?;
        client
            .get(url)
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("webfetch failed for {url}: {e}")))
    }
}

pub fn is_proxy_likely_err(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("proxy")
        || lower.contains("tunnel")
        || lower.contains("connection refused")
        || lower.contains("socks")
}

pub fn decode_response_bytes(bytes: &[u8], content_type: &str) -> String {
    if let Some(idx) = content_type.to_ascii_lowercase().find("charset=") {
        let cs = content_type[idx + 8..]
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"');
        if let Some(enc) = encoding_rs::Encoding::for_label(cs.as_bytes()) {
            let (cow, _, _) = enc.decode(bytes);
            return cow.into_owned();
        }
    }
    let mut detector = EncodingDetector::new();
    detector.feed(bytes, true);
    let enc = detector.guess(None, true);
    let (cow, _, _) = enc.decode(bytes);
    cow.into_owned()
}

pub fn extract_recon(html: &str) -> (String, String, Vec<FormRecon>, Vec<String>, Vec<String>) {
    let doc = Html::parse_document(html);
    let title = Selector::parse("title")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|el| one_line(&el.text().collect::<String>()))
        .unwrap_or_default();

    let mut forms = Vec::new();
    if let Ok(form_sel) = Selector::parse("form") {
        let input_sel = Selector::parse("input, select, textarea").ok();
        for f in doc.select(&form_sel) {
            let action = f.value().attr("action").unwrap_or("").to_string();
            let method = f
                .value()
                .attr("method")
                .unwrap_or("GET")
                .to_ascii_uppercase();
            let mut inputs = Vec::new();
            if let Some(ref isel) = input_sel {
                for inp in f.select(isel) {
                    let name = inp.value().attr("name").unwrap_or("");
                    let typ = inp.value().attr("type").unwrap_or("text");
                    if !name.is_empty() {
                        inputs.push(format!("{name}:{typ}"));
                    }
                }
            }
            forms.push(FormRecon {
                action,
                method,
                inputs,
            });
        }
    }

    let mut links = Vec::new();
    if let Ok(a_sel) = Selector::parse("a[href]") {
        for a in doc.select(&a_sel) {
            if let Some(href) = a.value().attr("href") {
                let h = href.trim();
                if !h.is_empty() && !h.starts_with("javascript:") && !links.contains(&h.to_string())
                {
                    links.push(h.to_string());
                    if links.len() >= 200 {
                        break;
                    }
                }
            }
        }
    }

    let mut scripts = Vec::new();
    if let Ok(sc_sel) = Selector::parse("script[src]") {
        for sc in doc.select(&sc_sel) {
            if let Some(src) = sc.value().attr("src") {
                let s = src.trim();
                if !s.is_empty() && !scripts.contains(&s.to_string()) {
                    scripts.push(s.to_string());
                    if scripts.len() >= 100 {
                        break;
                    }
                }
            }
        }
    }

    let body_text = Selector::parse("body")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|el| {
            let mut out = String::new();
            for chunk in el.text() {
                let t = chunk.trim();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
            }
            out
        })
        .unwrap_or_default();

    (title, body_text, forms, links, scripts)
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn truncate_chars(s: &str, max_chars: usize) -> (String, bool) {
    let mut iter = s.char_indices();
    if let Some((byte_idx, _)) = iter.nth(max_chars) {
        (format!("{}...(truncated)", &s[..byte_idx]), true)
    } else {
        (s.to_string(), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_recon_reads_forms_links_scripts_and_title() {
        let html = r#"
        <html><head><title>  Login   Portal </title></head>
        <body>
            <h1>Sign In</h1>
            <form action="/api/login" method="post">
                <input name="username" type="text" />
                <input name="password" type="password" />
            </form>
            <a href="/dashboard">Dashboard</a>
            <script src="/static/app.js"></script>
        </body></html>"#;
        let (title, md, forms, links, scripts) = extract_recon(html);
        assert_eq!(title, "Login Portal");
        assert!(md.contains("Sign In"));
        assert_eq!(forms.len(), 1);
        assert_eq!(forms[0].method, "POST");
        assert_eq!(forms[0].inputs, vec!["username:text", "password:password"]);
        assert_eq!(links, vec!["/dashboard"]);
        assert_eq!(scripts, vec!["/static/app.js"]);
    }
}
