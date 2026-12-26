use artex_core::error::{AppError, AppResult};
use dashmap::DashMap;
use rcgen::{BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, KeyPair};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::path::Path;
use std::sync::Arc;

/// Root Certificate Authority that generates and caches per-host leaf TLS configs for MITM recording.
#[derive(Clone)]
pub struct CaAuthority {
    ca_cert_pem: String,
    ca_key_pem: String,
    leaf_cache: Arc<DashMap<String, Arc<ServerConfig>>>,
}

impl CaAuthority {
    pub fn load_or_create(dir: &Path) -> AppResult<Self> {
        std::fs::create_dir_all(dir)?;
        let cert_path = dir.join("artex-ca.crt");
        let key_path = dir.join("artex-ca.key");
        if cert_path.exists() && key_path.exists() {
            let ca_cert_pem = std::fs::read_to_string(&cert_path)?;
            let ca_key_pem = std::fs::read_to_string(&key_path)?;
            return Ok(Self {
                ca_cert_pem,
                ca_key_pem,
                leaf_cache: Arc::new(DashMap::new()),
            });
        }

        let key_pair = KeyPair::generate()
            .map_err(|e| AppError::Internal(format!("CA keygen failed: {e}")))?;
        let mut params = CertificateParams::new(Vec::<String>::new())
            .map_err(|e| AppError::Internal(format!("CA params failed: {e}")))?;
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, "ARTEX Local Recording CA");
        dn.push(DnType::OrganizationName, "ARTEX");
        params.distinguished_name = dn;
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| AppError::Internal(format!("CA self-sign failed: {e}")))?;
        let ca_cert_pem = cert.pem();
        let ca_key_pem = key_pair.serialize_pem();
        std::fs::write(&cert_path, &ca_cert_pem)?;
        std::fs::write(&key_path, &ca_key_pem)?;
        set_owner_only_perms(&key_path);
        Ok(Self {
            ca_cert_pem,
            ca_key_pem,
            leaf_cache: Arc::new(DashMap::new()),
        })
    }

    pub fn ca_cert_pem(&self) -> &str {
        &self.ca_cert_pem
    }

    pub fn server_config_for_host(&self, host: &str) -> AppResult<Arc<ServerConfig>> {
        let key = host.to_ascii_lowercase();
        if let Some(cfg) = self.leaf_cache.get(&key) {
            return Ok(cfg.clone());
        }

        let ca_key = KeyPair::from_pem(&self.ca_key_pem)
            .map_err(|e| AppError::Internal(format!("CA key parse failed: {e}")))?;
        let mut ca_params = CertificateParams::new(Vec::<String>::new())
            .map_err(|e| AppError::Internal(format!("CA params failed: {e}")))?;
        let mut ca_dn = DistinguishedName::new();
        ca_dn.push(DnType::CommonName, "ARTEX Local Recording CA");
        ca_dn.push(DnType::OrganizationName, "ARTEX");
        ca_params.distinguished_name = ca_dn;
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca_cert = ca_params
            .self_signed(&ca_key)
            .map_err(|e| AppError::Internal(format!("CA reconstruct failed: {e}")))?;

        let leaf_key = KeyPair::generate()
            .map_err(|e| AppError::Internal(format!("leaf keygen failed: {e}")))?;
        let mut leaf_params = CertificateParams::new(vec![key.clone()])
            .map_err(|e| AppError::Internal(format!("leaf params failed: {e}")))?;
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, key.clone());
        leaf_params.distinguished_name = dn;
        let leaf_cert = leaf_params
            .signed_by(&leaf_key, &ca_cert, &ca_key)
            .map_err(|e| AppError::Internal(format!("leaf sign failed: {e}")))?;

        let cert_chain = vec![CertificateDer::from(leaf_cert.der().to_vec())];
        let priv_key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| AppError::Internal(format!("rustls protocol versions failed: {e}")))?
            .with_no_client_auth()
            .with_single_cert(cert_chain, priv_key)
            .map_err(|e| AppError::Internal(format!("rustls ServerConfig failed: {e}")))?;
        let arc_cfg = Arc::new(cfg);
        self.leaf_cache.insert(key, arc_cfg.clone());
        Ok(arc_cfg)
    }
}

#[cfg(unix)]
fn set_owner_only_perms(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_owner_only_perms(_path: &Path) {}
