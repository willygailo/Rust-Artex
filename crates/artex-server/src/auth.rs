use crate::state::BasicAuthRuntime;
use artex_core::password::{constant_time_eq, sha256_hex, verify_password};
use base64::Engine as _;
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JwtClaims {
    pub sub: String,
    pub role: String,
    pub exp: usize,
    pub iat: usize,
}

pub fn sign_jwt(secret: &[u8], username: &str, ttl_secs: i64) -> Result<String, jsonwebtoken::errors::Error> {
    let now = chrono::Utc::now().timestamp() as usize;
    let claims = JwtClaims {
        sub: username.to_string(),
        role: "admin".to_string(),
        iat: now,
        exp: (now as i64 + ttl_secs) as usize,
    };
    encode(&Header::default(), &claims, &EncodingKey::from_secret(secret))
}

pub fn verify_jwt(secret: &[u8], token: &str) -> Option<JwtClaims> {
    let data = decode::<JwtClaims>(
        token,
        &DecodingKey::from_secret(secret),
        &Validation::default(),
    )
    .ok()?;
    Some(data.claims)
}

pub fn verify_basic_header(cfg: &BasicAuthRuntime, header_val: &str) -> bool {
    let Some(b64) = header_val.strip_prefix("Basic ") else {
        return false;
    };
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) else {
        return false;
    };
    let Ok(pair) = std::str::from_utf8(&decoded) else {
        return false;
    };
    let Some((u, p)) = pair.split_once(':') else {
        return false;
    };
    constant_time_eq(u.as_bytes(), cfg.username.as_bytes())
        && verify_password(p, &cfg.password_hash)
}

pub fn make_basic_cookie_token(secret: &[u8], epoch: u64) -> String {
    let mut data = secret.to_vec();
    data.extend_from_slice(format!(":basic:{epoch}").as_bytes());
    sha256_hex(&data)
}

/// Resolves real client IP honoring `X-Forwarded-For` from right to left only through trusted proxies.
pub fn resolve_client_ip(
    peer_ip: IpAddr,
    xff_header: Option<&str>,
    trusted_proxies: &[String],
) -> IpAddr {
    if trusted_proxies.is_empty() {
        return peer_ip;
    }
    if !ip_in_cidrs(peer_ip, trusted_proxies) {
        return peer_ip;
    }
    let Some(xff) = xff_header else {
        return peer_ip;
    };
    let chain: Vec<IpAddr> = xff
        .split(',')
        .filter_map(|s| s.trim().parse::<IpAddr>().ok())
        .collect();
    for addr in chain.into_iter().rev() {
        if !ip_in_cidrs(addr, trusted_proxies) {
            return addr;
        }
    }
    peer_ip
}

pub fn ip_in_cidrs(ip: IpAddr, entries: &[String]) -> bool {
    for raw in entries {
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        if let Ok(net) = s.parse::<ipnetwork::IpNetwork>()
            && net.contains(ip)
        {
            return true;
        }
        if let Ok(exact) = s.parse::<IpAddr>()
            && exact == ip
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwt_and_xff_trusted_proxy() {
        let tok = sign_jwt(b"secret-key-bytes-123456", "admin", 3600).expect("sign");
        let claims = verify_jwt(b"secret-key-bytes-123456", &tok).expect("verify");
        assert_eq!(claims.sub, "admin");
        assert!(verify_jwt(b"wrong-key", &tok).is_none());

        let trusted = vec!["10.0.0.0/8".into()];
        let real = resolve_client_ip(
            "10.0.0.5".parse().unwrap(),
            Some("1.2.3.4, 203.0.113.7, 10.0.0.2"),
            &trusted,
        );
        assert_eq!(real, "203.0.113.7".parse::<IpAddr>().unwrap());
        // Untrusted direct peer must ignore spoofed XFF
        let spoofed = resolve_client_ip(
            "198.51.100.9".parse().unwrap(),
            Some("203.0.113.7"),
            &trusted,
        );
        assert_eq!(spoofed, "198.51.100.9".parse::<IpAddr>().unwrap());
    }
}
