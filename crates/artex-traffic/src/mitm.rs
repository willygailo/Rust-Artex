use crate::ca::CaAuthority;
use crate::egress_blacklist::EgressBlacklist;
use artex_core::error::AppResult;
use artex_db::{ExchangeRow, SqliteTrafficStore};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tracing::{debug, info, warn};

#[derive(Clone)]
pub struct MitmProxyServer {
    ca: CaAuthority,
    store: SqliteTrafficStore,
    blacklist: EgressBlacklist,
    client: reqwest::Client,
}

impl MitmProxyServer {
    pub fn new(ca: CaAuthority, store: SqliteTrafficStore, blacklist: EgressBlacklist) -> Self {
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .expect("reqwest client");
        Self {
            ca,
            store,
            blacklist,
            client,
        }
    }

    pub async fn serve(self, bind_addr: SocketAddr) -> AppResult<()> {
        let listener = TcpListener::bind(bind_addr).await?;
        info!(%bind_addr, "MITM recording proxy listening");
        loop {
            let (stream, peer) = listener.accept().await?;
            let me = self.clone();
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let svc = service_fn(move |req| {
                    let inner = me.clone();
                    async move { inner.handle_proxy_req(req, peer).await }
                });
                if let Err(e) = hyper::server::conn::http1::Builder::new()
                    .preserve_header_case(true)
                    .title_case_headers(true)
                    .serve_connection(io, svc)
                    .with_upgrades()
                    .await
                {
                    debug!(%peer, error = %e, "proxy connection closed");
                }
            });
        }
    }

    async fn handle_proxy_req(
        self,
        req: Request<Incoming>,
        peer: SocketAddr,
    ) -> Result<Response<Full<Bytes>>, hyper::Error> {
        if req.method() == Method::CONNECT {
            let authority = req.uri().authority().map(|a| a.to_string()).unwrap_or_default();
            let host = authority.split(':').next().unwrap_or(&authority).to_string();
            if let Some(reason) = self.blacklist.check(&host, None) {
                self.blacklist.record_event(&host, &peer.ip().to_string(), &reason);
                return Ok(text_resp(StatusCode::FORBIDDEN, &reason));
            }
            let me = self.clone();
            tokio::spawn(async move {
                match hyper::upgrade::on(req).await {
                    Ok(upgraded) => {
                        if let Err(e) = me.tunnel_mitm(upgraded, host, authority, peer).await {
                            warn!(error = %e, "MITM tunnel error");
                        }
                    }
                    Err(e) => warn!(error = %e, "CONNECT upgrade failed"),
                }
            });
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .body(Full::new(Bytes::new()))
                .unwrap());
        }

        // Plain HTTP proxy request
        let url_str = req.uri().to_string();
        let host = req
            .uri()
            .host()
            .map(String::from)
            .or_else(|| {
                req.headers()
                    .get("host")
                    .and_then(|v| v.to_str().ok())
                    .map(|h| h.split(':').next().unwrap_or(h).to_string())
            })
            .unwrap_or_default();
        Ok(self.forward_and_record(req, &url_str, &host, peer).await)
    }

    async fn tunnel_mitm(
        self,
        upgraded: hyper::upgrade::Upgraded,
        host: String,
        authority: String,
        peer: SocketAddr,
    ) -> AppResult<()> {
        let tls_cfg = self.ca.server_config_for_host(&host)?;
        let acceptor = TlsAcceptor::from(tls_cfg);
        let tls_stream = acceptor
            .accept(TokioIo::new(upgraded))
            .await
            .map_err(|e| artex_core::error::AppError::Internal(format!("TLS accept failed: {e}")))?;
        let io = TokioIo::new(tls_stream);
        let svc = service_fn(move |req: Request<Incoming>| {
            let me = self.clone();
            let path = req
                .uri()
                .path_and_query()
                .map(|p| p.as_str())
                .unwrap_or("/");
            let full_url = format!("https://{authority}{path}");
            let h = host.clone();
            async move { Ok::<_, hyper::Error>(me.forward_and_record(req, &full_url, &h, peer).await) }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .serve_connection(io, svc)
            .await;
        Ok(())
    }

    async fn forward_and_record(
        self,
        req: Request<Incoming>,
        full_url: &str,
        host: &str,
        peer: SocketAddr,
    ) -> Response<Full<Bytes>> {
        if let Some(reason) = self.blacklist.check(host, None) {
            self.blacklist.record_event(host, &peer.ip().to_string(), &reason);
            return text_resp(StatusCode::FORBIDDEN, &reason);
        }
        let method_str = req.method().to_string();
        let path_str = req.uri().path().to_string();
        let req_headers = req.headers().clone();
        let req_head = format_head(&method_str, full_url, &req_headers);
        let req_bytes = req
            .into_body()
            .collect()
            .await
            .map(|b| b.to_bytes())
            .unwrap_or_default();

        let mut upstream = self
            .client
            .request(
                reqwest::Method::from_bytes(method_str.as_bytes()).unwrap_or(reqwest::Method::GET),
                full_url,
            )
            .body(req_bytes.clone());
        for (k, v) in &req_headers {
            let kl = k.as_str().to_ascii_lowercase();
            if matches!(kl.as_str(), "host" | "proxy-connection" | "proxy-authorization" | "content-length") {
                continue;
            }
            upstream = upstream.header(k.as_str(), v.as_bytes());
        }

        let resp = match upstream.send().await {
            Ok(r) => r,
            Err(e) => return text_resp(StatusCode::BAD_GATEWAY, &format!("upstream error: {e}")),
        };
        let status_u16 = resp.status().as_u16();
        let status = StatusCode::from_u16(status_u16).unwrap_or(StatusCode::BAD_GATEWAY);
        let resp_headers = resp.headers().clone();
        let content_type = resp_headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let resp_bytes = resp.bytes().await.unwrap_or_default();
        let resp_head = format_resp_head(status_u16, &resp_headers);

        let ex = ExchangeRow {
            id: uuid::Uuid::new_v4().to_string(),
            ts: chrono::Utc::now().timestamp_millis(),
            host: host.to_string(),
            method: method_str,
            url_template: path_str.clone(),
            url: full_url.to_string(),
            status: i32::from(status_u16),
            content_type,
            req_len: req_bytes.len() as i64,
            resp_len: resp_bytes.len() as i64,
            path: path_str,
            sandbox_scope: String::new(),
            sandbox_owner_id: String::new(),
            container_id: String::new(),
            session_id: String::new(),
            intent_id: 0,
            src_ip: peer.ip().to_string(),
        };
        let _ = self
            .store
            .insert_exchange(&ex, &req_head, &req_bytes, &resp_head, &resp_bytes);

        let mut builder = Response::builder().status(status);
        for (k, v) in &resp_headers {
            let kl = k.as_str().to_ascii_lowercase();
            if matches!(kl.as_str(), "transfer-encoding" | "connection") {
                continue;
            }
            builder = builder.header(k.as_str(), v.as_bytes());
        }
        builder.body(Full::new(resp_bytes)).unwrap_or_else(|_| {
            text_resp(StatusCode::INTERNAL_SERVER_ERROR, "response build error")
        })
    }
}

fn format_head(method: &str, url: &str, headers: &hyper::HeaderMap) -> String {
    let mut s = format!("{method} {url} HTTP/1.1\r\n");
    for (k, v) in headers {
        s.push_str(&format!("{k}: {}\r\n", v.to_str().unwrap_or("")));
    }
    s
}

fn format_resp_head(status: u16, headers: &reqwest::header::HeaderMap) -> String {
    let mut s = format!("HTTP/1.1 {status}\r\n");
    for (k, v) in headers {
        s.push_str(&format!("{k}: {}\r\n", v.to_str().unwrap_or("")));
    }
    s
}

fn text_resp(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "text/plain; charset=utf-8")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}

/// Checks if a TCP stream's destination matches a basic transparent relay target.
pub async fn tcp_passthrough(mut inbound: TcpStream, target: SocketAddr) -> std::io::Result<(u64, u64)> {
    let mut outbound = TcpStream::connect(target).await?;
    tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await
}
