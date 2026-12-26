use crate::error::{AppError, AppResult};
use reqwest::{Client, Proxy};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HttpClientOptions {
    pub proxy_url: Option<String>,
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub accept_invalid_certs: bool,
    pub user_agent: Option<String>,
    pub follow_redirects: bool,
}

impl Default for HttpClientOptions {
    fn default() -> Self {
        Self {
            proxy_url: None,
            timeout: Duration::from_secs(120),
            connect_timeout: Duration::from_secs(20),
            accept_invalid_certs: false,
            user_agent: None,
            follow_redirects: true,
        }
    }
}

pub fn build_client(opts: &HttpClientOptions) -> AppResult<Client> {
    let mut builder = Client::builder()
        .timeout(opts.timeout)
        .connect_timeout(opts.connect_timeout)
        .danger_accept_invalid_certs(opts.accept_invalid_certs);

    if !opts.follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    if let Some(ua) = &opts.user_agent {
        builder = builder.user_agent(ua.clone());
    }
    if let Some(proxy_str) = &opts.proxy_url {
        let trimmed = proxy_str.trim();
        if !trimmed.is_empty() {
            let proxy = Proxy::all(trimmed).map_err(|e| {
                AppError::BadRequest(format!("invalid proxy URL '{trimmed}': {e}"))
            })?;
            builder = builder.proxy(proxy);
        }
    } else {
        // Explicit direct mode prevents accidental ambient HTTP_PROXY hijacking
        builder = builder.no_proxy();
    }

    builder
        .build()
        .map_err(|e| AppError::Internal(format!("failed to build HTTP client: {e}")))
}
