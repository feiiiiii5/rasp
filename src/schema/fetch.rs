use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use url::Position;

use crate::output::hex;

#[derive(Debug, Clone)]
pub(crate) struct Fetcher {
    pub(crate) cache: PathBuf,
    pub(crate) offline: bool,
    pub(crate) refresh: bool,
}

pub(crate) struct Timeouts {
    pub(crate) connect: Duration,
    pub(crate) response: Duration,
    pub(crate) stall: Duration,
    pub(crate) total: Duration,
    pub(crate) backoff: &'static [Duration],
}

const DOWNLOAD: Timeouts = Timeouts {
    connect: Duration::from_secs(10),
    response: Duration::from_secs(30),
    stall: Duration::from_secs(30),
    total: Duration::from_mins(15),
    backoff: &[Duration::from_secs(1), Duration::from_secs(3)],
};

const SILENT_FOR: Duration = Duration::from_mins(1);

pub(crate) type Silent = Mutex<BTreeMap<String, Instant>>;

pub(crate) fn tls() -> ureq::tls::TlsConfig {
    #[expect(
        deprecated,
        reason = "ring builds on every release target without extra toolchains"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let crypto = Arc::new(provider);
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(roots())
        .unversioned_rustls_crypto_provider(crypto)
        .build()
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn missing_roots() -> &'static [rustls::pki_types::CertificateDer<'static>] {
    static MISSING: OnceLock<bool> = OnceLock::new();
    let missing = *MISSING.get_or_init(|| {
        let configured = ["SSL_CERT_FILE", "SSL_CERT_DIR"]
            .iter()
            .any(|name| std::env::var_os(name).is_some());
        !configured && rustls_native_certs::load_native_certs().certs.is_empty()
    });
    if missing {
        webpki_root_certs::TLS_SERVER_ROOT_CERTS
    } else {
        &[]
    }
}

#[cfg(not(all(unix, not(target_vendor = "apple"))))]
const fn missing_roots() -> &'static [rustls::pki_types::CertificateDer<'static>] {
    &[]
}

fn roots() -> ureq::tls::RootCerts {
    let missing = missing_roots();
    if missing.is_empty() {
        return ureq::tls::RootCerts::PlatformVerifier;
    }
    missing
        .iter()
        .map(|root| ureq::tls::Certificate::from_der(root))
        .into()
}

pub(crate) fn root_file() -> Result<Option<tempfile::NamedTempFile>> {
    let missing = missing_roots();
    if missing.is_empty() {
        return Ok(None);
    }
    let mut file = tempfile::NamedTempFile::new()?;
    file.write_all(pem(missing).as_bytes())?;
    Ok(Some(file))
}

fn pem(roots: &[rustls::pki_types::CertificateDer<'_>]) -> String {
    let mut text = String::new();
    for root in roots {
        text.push_str("-----BEGIN CERTIFICATE-----\n");
        for (index, char) in STANDARD.encode(root).chars().enumerate() {
            if index > 0 && index % 64 == 0 {
                text.push('\n');
            }
            text.push(char);
        }
        text.push_str("\n-----END CERTIFICATE-----\n");
    }
    text
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .tls_config(tls())
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(concat!("rasp/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

pub(crate) fn download_agent(timeouts: &Timeouts) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_connect(Some(timeouts.connect))
        .timeout_recv_response(Some(timeouts.response))
        .timeout_per_read(Some(timeouts.stall))
        .timeout_global(Some(timeouts.total))
        .user_agent(concat!("rasp/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub(crate) fn download(what: &str, url: &str, limit: u64) -> Result<Vec<u8>> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    static SILENT: Silent = Mutex::new(BTreeMap::new());
    let agent = AGENT.get_or_init(|| download_agent(&DOWNLOAD));
    download_with(agent, &DOWNLOAD, &SILENT, what, url, limit)
}

pub(crate) fn download_with(
    agent: &ureq::Agent,
    timeouts: &Timeouts,
    silent: &Silent,
    what: &str,
    url: &str,
    limit: u64,
) -> Result<Vec<u8>> {
    let host = url::Url::parse(url)?[Position::BeforeHost..Position::AfterPort].to_owned();
    let silent = || silent.lock().unwrap_or_else(PoisonError::into_inner);
    silent().retain(|_, since| since.elapsed() < SILENT_FOR);
    if silent().contains_key(&host) {
        bail!("cannot download {what} from {url}: {host} did not answer a moment ago");
    }
    let backoff = if silent().is_empty() {
        timeouts.backoff
    } else {
        &[]
    };
    let attempts = backoff.len() + 1;
    let mut attempt = 1;
    loop {
        let error = match fetch(agent, url, limit) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => error,
        };
        let pause = backoff.get(attempt - 1).filter(|_| transient(&error));
        let Some(pause) = pause else {
            let tries = if attempt > 1 {
                format!(" after {attempt} attempts")
            } else {
                String::new()
            };
            if transient(&error) && !matches!(error, ureq::Error::StatusCode(_)) {
                _ = silent().insert(host, Instant::now());
            }
            return Err(anyhow::Error::new(error)
                .context(format!("cannot download {what} from {url}{tries}")));
        };
        attempt += 1;
        let mut err = std::io::stderr().lock();
        drop(writeln!(
            err,
            "rasp: retrying download of {what} (attempt {attempt} of {attempts}): {error}"
        ));
        drop(err);
        std::thread::sleep(*pause);
    }
}

fn fetch(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>, ureq::Error> {
    agent
        .get(url)
        .call()?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
}

pub(crate) fn transient(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::StatusCode(code) => *code == 429 || (500..600).contains(code),
        ureq::Error::Timeout(_)
        | ureq::Error::Io(_)
        | ureq::Error::ConnectionFailed
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectProxyFailed(_) => true,
        _ => false,
    }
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
            return crate::engine::read_text(&path)
                .with_context(|| format!("cannot read {}", path.display()));
        }
        if !is_remote(location) {
            return crate::engine::read_text(location)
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

#[cfg(test)]
mod tests;
