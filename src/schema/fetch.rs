use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::output::hex;

#[derive(Debug, Clone)]
pub(crate) struct Fetcher {
    pub(crate) cache: PathBuf,
    pub(crate) offline: bool,
    pub(crate) refresh: bool,
}

fn build_agent(timeout: Duration) -> ureq::Agent {
    #[expect(
        deprecated,
        reason = "ring builds on every release target without extra toolchains"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let crypto = Arc::new(provider);
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(crypto)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .user_agent(concat!("rasp/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| build_agent(Duration::from_secs(30)))
}

pub(crate) fn download(url: &str, limit: u64) -> Result<Vec<u8>> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| build_agent(Duration::from_mins(15)));
    let mut response = agent
        .get(url)
        .call()
        .with_context(|| format!("cannot download {url}"))?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .with_context(|| format!("cannot read the download from {url}"))
}

pub(crate) fn is_remote(location: &str) -> bool {
    location.starts_with("http://") || location.starts_with("https://")
}

pub(crate) fn parse_text(text: &str, hint: &str) -> Result<Value> {
    let extension = Path::new(hint)
        .extension()
        .map_or_default(|e| e.to_string_lossy().to_ascii_lowercase());
    if extension == "yaml" || extension == "yml" {
        let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(text)?;
        return Ok(serde_json::to_value(yaml)?);
    }
    if extension == "toml" {
        let table: toml::Value = toml::from_str(text)?;
        return Ok(super::zod::toml_to_json(&table));
    }
    serde_json::from_str(text).or_else(|_| json5::from_str(text).map_err(|e| anyhow!("{e}")))
}

impl Fetcher {
    fn cached_path(&self, url: &str) -> PathBuf {
        self.cache
            .join(format!("{}.json", hex(&Sha256::digest(url.as_bytes()))))
    }

    pub(crate) fn text(&self, location: &str) -> Result<String> {
        if let Some(path) = location.strip_prefix("file://") {
            let path = url::Url::parse(location)
                .ok()
                .and_then(|u| u.to_file_path().ok())
                .unwrap_or_else(|| PathBuf::from(path));
            return std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read {}", path.display()));
        }
        if !is_remote(location) {
            return std::fs::read_to_string(location)
                .with_context(|| format!("cannot read {location}"));
        }
        let cached = self.cached_path(location);
        if !self.refresh
            && let Ok(text) = std::fs::read_to_string(&cached)
        {
            return Ok(text);
        }
        if self.offline {
            bail!("{location} is not cached and --offline is set");
        }
        let text = agent()
            .get(location)
            .call()
            .with_context(|| format!("cannot fetch {location}"))?
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()
            .with_context(|| format!("cannot read {location}"))?;
        if std::fs::create_dir_all(&self.cache).is_ok() {
            let staging = cached.with_extension("tmp");
            if std::fs::write(&staging, &text).is_ok() {
                drop(std::fs::rename(&staging, &cached));
            }
        }
        Ok(text)
    }

    pub(crate) fn value(&self, location: &str) -> Result<Value> {
        let text = self.text(location)?;
        let hint = location.split(['?', '#']).next().unwrap_or(location);
        parse_text(&text, hint)
            .with_context(|| format!("{location} is not valid JSON, YAML or TOML"))
    }
}

impl jsonschema::Retrieve for Fetcher {
    fn retrieve(
        &self,
        uri: &jsonschema::Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let location = uri.as_str();
        let location = location.split('#').next().unwrap_or(location);
        self.value(location)
            .map_err(|error| format!("{error:#}").into())
    }
}

pub(crate) fn file_uri(path: &Path) -> String {
    url::Url::from_file_path(path)
        .map_or_else(|()| format!("file://{}", path.display()), |u| u.to_string())
}
