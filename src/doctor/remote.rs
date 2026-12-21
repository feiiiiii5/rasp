use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{ED25519, UnparsedPublicKey};

use super::config::UrlPack;
use super::store::sha256_hex;
use crate::schema::fetch::{Timeouts, transient};

pub(crate) const LIMIT: u64 = 1 << 20;

pub(crate) const UNSIGNED: &str = "unsigned";

const TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_secs(10),
    response: Duration::from_secs(20),
    stall: Duration::from_secs(20),
    total: Duration::from_secs(60),
    backoff: &[Duration::from_secs(1), Duration::from_secs(3)],
};

pub(crate) fn is_url(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

pub(crate) fn check(text: &str) -> Result<()> {
    let mut url = url::Url::parse(text).context("a pack URL is not a valid URL")?;
    if !url.username().is_empty() || url.password().is_some() {
        _ = url.set_username("");
        _ = url.set_password(None);
        bail!(
            "pack {url}: a URL with a user or password would be written to the lock; use token-env for private hosting"
        );
    }
    if !secure(&url) {
        bail!("pack {text}: packs from a URL need https");
    }
    Ok(())
}

fn secure(url: &url::Url) -> bool {
    let loopback = match url.host() {
        Some(url::Host::Domain(domain)) => domain == "localhost",
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    };
    url.scheme() == "https" || (url.scheme() == "http" && loopback)
}

pub(crate) struct Token(String);

impl std::fmt::Debug for Token {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Token(<redacted>)")
    }
}

pub(crate) fn token(text: &str, options: Option<&UrlPack>) -> Result<Option<Token>> {
    let Some(name) = options.and_then(|options| options.token_env.as_deref()) else {
        return Ok(None);
    };
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(Some(Token(value.trim().to_owned()))),
        _ => bail!("pack {text} needs the token in {name}, which is not set"),
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(crate::schema::fetch::tls())
        .timeout_connect(Some(TIMEOUTS.connect))
        .timeout_recv_response(Some(TIMEOUTS.response))
        .timeout_per_read(Some(TIMEOUTS.stall))
        .timeout_global(Some(TIMEOUTS.total))
        .max_redirects(0)
        .user_agent(concat!("rasp/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

const REDIRECTS: usize = 5;

fn get(agent: &ureq::Agent, url: &str, token: Option<&Token>) -> Result<Vec<u8>, ureq::Error> {
    let bad = |error: url::ParseError| ureq::Error::BadUri(error.to_string());
    let first = url::Url::parse(url).map_err(bad)?;
    let mut next = first.clone();
    for _ in 0..=REDIRECTS {
        let mut call = agent.get(next.as_str());
        if let Some(token) = token.filter(|_| next.origin() == first.origin()) {
            call = call.header("Authorization", format!("Bearer {}", token.0));
        }
        let mut response = call.call()?;
        if !response.status().is_redirection() {
            return response.body_mut().with_config().limit(LIMIT).read_to_vec();
        }
        let location = response
            .headers()
            .get("Location")
            .and_then(|value| value.to_str().ok())
            .ok_or(ureq::Error::RedirectFailed)?;
        next = next.join(location).map_err(bad)?;
        if !secure(&next) {
            return Err(ureq::Error::RequireHttpsOnly(next.to_string()));
        }
    }
    Err(ureq::Error::TooManyRedirects)
}

pub(crate) fn download(url: &str, token: Option<&Token>) -> Result<Vec<u8>> {
    let agent = agent();
    let mut attempt = 0;
    loop {
        let error = match get(&agent, url, token) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => error,
        };
        let Some(pause) = TIMEOUTS.backoff.get(attempt).filter(|_| transient(&error)) else {
            return Err(anyhow::Error::new(error).context(format!("cannot download {url}")));
        };
        attempt += 1;
        std::thread::sleep(*pause);
    }
}

pub(crate) fn signature_url(text: &str) -> Result<String> {
    let mut url = url::Url::parse(text)?;
    let path = format!("{}.sig", url.path());
    url.set_path(&path);
    Ok(url.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Key {
    raw: Vec<u8>,
    pub(crate) signer: String,
}

pub(crate) fn key(root: &Path, text: &str, options: Option<&UrlPack>) -> Result<Option<Key>> {
    let Some(source) = options.and_then(|options| options.key.as_deref()) else {
        return Ok(None);
    };
    let pem = if source.contains("-----BEGIN PUBLIC KEY-----") {
        source.to_owned()
    } else {
        std::fs::read_to_string(root.join(source))
            .with_context(|| format!("pack {text}: cannot read the key {source}"))?
    };
    let raw = super::index::pem_key(&pem)
        .with_context(|| format!("pack {text}: the key is not an Ed25519 public key in PEM"))?;
    let signer = format!("ed25519:{}", sha256_hex(&raw).get(..16).unwrap_or_default());
    Ok(Some(Key { raw, signer }))
}

impl Key {
    pub(crate) fn verify(&self, text: &str, body: &[u8], signature: &[u8]) -> Result<()> {
        let compact: Vec<u8> = signature
            .iter()
            .copied()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        let decoded = STANDARD
            .decode(compact)
            .with_context(|| format!("pack {text}: the signature is not base64"))?;
        UnparsedPublicKey::new(&ED25519, &self.raw)
            .verify(body, &decoded)
            .map_err(|_| {
                anyhow::anyhow!(
                    "pack {text}: the signature does not match {}, so rasp refuses it",
                    self.signer
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Key, STANDARD, check, signature_url};
    use base64::Engine as _;

    #[test]
    fn urls_need_https_except_on_loopback_and_never_carry_a_user() {
        check("https://packs.acme.dev/team.json").unwrap();
        check("http://127.0.0.1:8080/team.json").unwrap();
        check("http://localhost/team.json").unwrap();
        check("http://[::1]/team.json").unwrap();
        let plain = check("http://packs.acme.dev/team.json").unwrap_err();
        assert!(plain.to_string().contains("need https"), "{plain}");
        let user = check("https://me:secret@packs.acme.dev/team.json").unwrap_err();
        assert!(user.to_string().contains("token-env"), "{user}");
        assert!(!user.to_string().contains("secret@"), "{user}");
    }

    #[test]
    fn a_wrapped_base64_signature_still_verifies() {
        let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[3; 32]).unwrap();
        let key = Key {
            raw: ring::signature::KeyPair::public_key(&pair)
                .as_ref()
                .to_vec(),
            signer: "ed25519:test".to_owned(),
        };
        let encoded = STANDARD.encode(pair.sign(b"pack").as_ref());
        let (head, tail) = encoded.split_at(76);
        let wrapped = format!("{head}\n{tail}\n");
        key.verify("team", b"pack", wrapped.as_bytes()).unwrap();
        assert!(key.verify("team", b"other", wrapped.as_bytes()).is_err());
    }

    #[test]
    fn the_signature_sits_next_to_the_pack_and_keeps_the_query() {
        assert_eq!(
            signature_url("https://h.dev/a/team.json?ref=v3").unwrap(),
            "https://h.dev/a/team.json.sig?ref=v3"
        );
    }
}
