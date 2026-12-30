use std::collections::HashMap;
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use parking_lot::Mutex;
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, SanType,
};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tapline_core::AppConfig;
use tapline_win::{dpapi_protect, dpapi_unprotect};
use time::{Duration, OffsetDateTime};

const LEAF_CACHE_MAX: usize = 512;

pub struct CertAuthority {
    ca_cert: Certificate,
    ca_key: KeyPair,
    ca_cert_der: Vec<u8>,
    ca_cert_pem: String,
    cert_pem_path: PathBuf,
    leaf_cache: Mutex<HashMap<String, Arc<ServerConfig>>>,
}

impl CertAuthority {
    pub fn load_or_create() -> Result<Self> {
        let dir = AppConfig::data_dir().join("ca");
        Self::load_or_create_in(&dir)
    }

    pub fn load_or_create_in(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let cert_pem_path = dir.join("tapline-root-ca.pem");
        let cert_der_path = dir.join("tapline-root-ca.cer");
        let key_dpapi_path = dir.join("tapline-root-ca.key.dpapi");

        if cert_pem_path.exists() && cert_der_path.exists() && key_dpapi_path.exists() {
            if let Ok(loaded) = Self::load_existing(&cert_pem_path, &cert_der_path, &key_dpapi_path)
            {
                return Ok(loaded);
            }
        }

        Self::generate_fresh(&cert_pem_path, &cert_der_path, &key_dpapi_path)
    }

    pub fn regenerate(&self) -> Result<Self> {
        let dir = self
            .cert_pem_path
            .parent()
            .ok_or_else(|| anyhow!("missing CA dir"))?;
        let cert_pem_path = dir.join("tapline-root-ca.pem");
        let cert_der_path = dir.join("tapline-root-ca.cer");
        let key_dpapi_path = dir.join("tapline-root-ca.key.dpapi");
        Self::generate_fresh(&cert_pem_path, &cert_der_path, &key_dpapi_path)
    }

    fn load_existing(
        cert_pem_path: &Path,
        cert_der_path: &Path,
        key_dpapi_path: &Path,
    ) -> Result<Self> {
        let ca_cert_pem = fs::read_to_string(cert_pem_path)?;
        let ca_cert_der = fs::read(cert_der_path)?;
        let encrypted_key = fs::read(key_dpapi_path)?;
        let key_pem_bytes = dpapi_unprotect(&encrypted_key)?;
        let key_pem = String::from_utf8(key_pem_bytes)?;
        let ca_key = KeyPair::from_pem(&key_pem)?;
        let params = CertificateParams::from_ca_cert_pem(&ca_cert_pem)?;
        let ca_cert = params.self_signed(&ca_key)?;
        Ok(Self {
            ca_cert,
            ca_key,
            ca_cert_der,
            ca_cert_pem,
            cert_pem_path: cert_pem_path.to_path_buf(),
            leaf_cache: Mutex::new(HashMap::new()),
        })
    }

    fn generate_fresh(
        cert_pem_path: &Path,
        cert_der_path: &Path,
        key_dpapi_path: &Path,
    ) -> Result<Self> {
        let ca_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
            .context("generating Tapline Root CA keypair")?;
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        params
            .distinguished_name
            .push(DnType::CommonName, "Tapline Local Root CA");
        params
            .distinguished_name
            .push(DnType::OrganizationName, "Tapline Proxy");
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(1);
        params.not_after = now + Duration::days(3650);

        let ca_cert = params.self_signed(&ca_key)?;
        let ca_cert_pem = ca_cert.pem();
        let ca_cert_der = ca_cert.der().to_vec();

        let protected_key = dpapi_protect(ca_key.serialize_pem().as_bytes())?;
        fs::write(cert_pem_path, &ca_cert_pem)?;
        fs::write(cert_der_path, &ca_cert_der)?;
        fs::write(key_dpapi_path, &protected_key)?;

        Ok(Self {
            ca_cert,
            ca_key,
            ca_cert_der,
            ca_cert_pem,
            cert_pem_path: cert_pem_path.to_path_buf(),
            leaf_cache: Mutex::new(HashMap::new()),
        })
    }

    pub fn cert_der(&self) -> &[u8] {
        &self.ca_cert_der
    }

    pub fn cert_pem(&self) -> &str {
        &self.ca_cert_pem
    }

    pub fn cert_pem_path(&self) -> &Path {
        &self.cert_pem_path
    }

    pub fn cert_cer_path(&self) -> PathBuf {
        self.cert_pem_path.with_extension("cer")
    }

    pub fn server_config_for_host(&self, host: &str) -> Result<Arc<ServerConfig>> {
        let key = host.to_ascii_lowercase();
        {
            let cache = self.leaf_cache.lock();
            if let Some(cfg) = cache.get(&key) {
                return Ok(cfg.clone());
            }
        }

        let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params
            .distinguished_name
            .push(DnType::CommonName, host.to_string());
        if let Ok(ip) = host.parse::<IpAddr>() {
            params.subject_alt_names = vec![SanType::IpAddress(ip)];
        } else {
            params.subject_alt_names = vec![SanType::DnsName(host.try_into()?)];
        }
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(1);
        // Chromium enforces <= 398 days for leaf certs.
        params.not_after = now + Duration::days(365);

        let leaf_cert = params.signed_by(&leaf_key, &self.ca_cert, &self.ca_key)?;
        let cert_chain = vec![
            CertificateDer::from(leaf_cert.der().to_vec()),
            CertificateDer::from(self.ca_cert_der.clone()),
        ];
        let priv_key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));

        #[allow(deprecated)]
        let mut cfg = ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(cert_chain, priv_key)?;
        cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let cfg = Arc::new(cfg);

        let mut cache = self.leaf_cache.lock();
        if cache.len() >= LEAF_CACHE_MAX {
            cache.clear();
        }
        cache.insert(key, cfg.clone());
        Ok(cfg)
    }
}
