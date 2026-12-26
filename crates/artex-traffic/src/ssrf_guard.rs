use std::net::IpAddr;

#[derive(Debug, Clone, Copy)]
pub struct SsrfPolicy {
    pub allow_private_lan: bool,
    pub block_loopback: bool,
    pub block_link_local: bool,
}

impl Default for SsrfPolicy {
    fn default() -> Self {
        Self {
            allow_private_lan: false,
            block_loopback: true,
            block_link_local: true,
        }
    }
}

pub fn validate_target_ip(ip: IpAddr, policy: SsrfPolicy) -> Result<(), &'static str> {
    match ip {
        IpAddr::V4(v4) => {
            if policy.block_loopback && v4.is_loopback() {
                return Err("loopback address blocked");
            }
            if v4.is_unspecified() {
                return Err("unspecified address blocked");
            }
            if policy.block_link_local && v4.is_link_local() {
                return Err("link-local/metadata address blocked");
            }
            if !policy.allow_private_lan && v4.is_private() {
                return Err("private RFC1918 address blocked");
            }
            if v4.is_multicast() || v4.is_broadcast() {
                return Err("multicast/broadcast address blocked");
            }
        }
        IpAddr::V6(v6) => {
            if policy.block_loopback && v6.is_loopback() {
                return Err("IPv6 loopback blocked");
            }
            if v6.is_unspecified() {
                return Err("IPv6 unspecified blocked");
            }
            if policy.block_link_local && (v6.segments()[0] & 0xffc0) == 0xfe80 {
                return Err("IPv6 link-local blocked");
            }
            if !policy.allow_private_lan && (v6.segments()[0] & 0xfe00) == 0xfc00 {
                return Err("IPv6 unique-local blocked");
            }
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return validate_target_ip(IpAddr::V4(mapped), policy);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_metadata_and_loopback() {
        let p = SsrfPolicy::default();
        assert!(validate_target_ip("127.0.0.1".parse().unwrap(), p).is_err());
        assert!(validate_target_ip("169.254.169.254".parse().unwrap(), p).is_err());
        assert!(validate_target_ip("10.0.0.1".parse().unwrap(), p).is_err());
        assert!(validate_target_ip("93.184.216.34".parse().unwrap(), p).is_ok());

        let lan_ok = SsrfPolicy {
            allow_private_lan: true,
            ..Default::default()
        };
        assert!(validate_target_ip("10.0.0.1".parse().unwrap(), lan_ok).is_ok());
        assert!(validate_target_ip("127.0.0.1".parse().unwrap(), lan_ok).is_err());
    }
}
