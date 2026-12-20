use std::collections::BTreeMap;

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use semver::{Version, VersionReq};
use serde::Deserialize;

pub(crate) const INDEX_URL: &str = "https://rasp.pulkit.page/doctor/v1/index.json";

const KEYS: &[(&str, &str)] = &[(
    "rasp-2026",
    include_str!("../../data/doctor/keys/rasp-2026.pem"),
)];

const SPKI_ED25519: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

pub(crate) const TEST_KEY_ID: &str = "test";

fn debug_override(name: &str, debug: bool) -> Option<String> {
    if debug {
        std::env::var(name).ok().filter(|value| !value.is_empty())
    } else {
        None
    }
}

pub(crate) fn index_url() -> String {
    debug_override("RASP_DOCTOR_INDEX_URL", cfg!(debug_assertions))
        .unwrap_or_else(|| INDEX_URL.to_owned())
}

fn test_key() -> Option<Vec<u8>> {
    debug_override("RASP_DOCTOR_TEST_KEY", cfg!(debug_assertions))
        .and_then(|encoded| STANDARD.decode(encoded.trim()).ok())
}

fn pem_key(pem: &str) -> Result<Vec<u8>> {
    let body: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = STANDARD
        .decode(body.trim())
        .context("a built-in doctor key is not base64")?;
    der.strip_prefix(&SPKI_ED25519)
        .filter(|key| key.len() == 32)
        .map(<[u8]>::to_vec)
        .context("a built-in doctor key is not an Ed25519 public key")
}

fn trusted_key(key_id: &str, extra: Option<Vec<u8>>) -> Result<Vec<u8>> {
    if let Some((_, pem)) = KEYS.iter().find(|(id, _)| *id == key_id) {
        return pem_key(pem);
    }
    if key_id == TEST_KEY_ID
        && let Some(key) = extra
    {
        return Ok(key);
    }
    bail!("the pack index is signed with key {key_id}, which this rasp does not trust")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    key_id: String,
    algorithm: String,
    signature: String,
    index: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Index {
    #[serde(skip)]
    pub(crate) key_id: String,
    pub(crate) schema_version: u32,
    pub(crate) serial: u64,
    pub(crate) expires: String,
    #[serde(default)]
    pub(crate) packs: BTreeMap<String, Vec<Entry>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    pub(crate) version: Version,
    pub(crate) min_rasp: Version,
    pub(crate) sha256: String,
    pub(crate) size: u64,
    pub(crate) path: String,
}

pub(crate) fn open(bytes: &[u8]) -> Result<Index> {
    open_with(bytes, test_key())
}

fn open_with(bytes: &[u8], extra: Option<Vec<u8>>) -> Result<Index> {
    let envelope: Envelope =
        serde_json::from_slice(bytes).context("the pack index is not a signed index")?;
    if envelope.algorithm != "ed25519" {
        bail!(
            "the pack index is signed with {}, not ed25519",
            envelope.algorithm
        );
    }
    let key = trusted_key(&envelope.key_id, extra)?;
    let signature = STANDARD
        .decode(envelope.signature.trim())
        .context("the pack index signature is not base64")?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &key)
        .verify(envelope.index.as_bytes(), &signature)
        .map_err(|_| anyhow!("the pack index signature does not verify, so rasp refuses it"))?;
    let mut index: Index =
        serde_json::from_str(&envelope.index).context("the signed pack index is not valid")?;
    index.key_id = envelope.key_id;
    if index.schema_version != 1 {
        bail!(
            "the pack index has schema version {}; this rasp reads version 1, so update rasp",
            index.schema_version
        );
    }
    _ = index.expires_at()?;
    Ok(index)
}

impl Index {
    pub(crate) fn expires_at(&self) -> Result<jiff::Timestamp> {
        self.expires
            .parse()
            .with_context(|| format!("the pack index expiry {} is not a time", self.expires))
    }

    pub(crate) fn expired(&self, now: jiff::Timestamp) -> bool {
        self.expires_at().map_or(true, |expires| expires <= now)
    }

    pub(crate) fn pick(&self, name: &str, range: &VersionReq, current: &Version) -> Option<&Entry> {
        self.packs
            .get(name)?
            .iter()
            .filter(|entry| range.matches(&entry.version) && entry.min_rasp <= *current)
            .max_by(|a, b| a.version.cmp(&b.version))
    }
}

pub(crate) fn entry_url(index_url: &str, path: &str) -> String {
    let base = index_url
        .rsplit_once('/')
        .map_or(index_url, |(base, _)| base);
    format!("{base}/{}", path.trim_start_matches('/'))
}

#[cfg(test)]
pub(crate) mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use ring::signature::{Ed25519KeyPair, KeyPair as _};
    use semver::{Version, VersionReq};
    use serde_json::json;

    use super::{TEST_KEY_ID, open_with};

    pub(crate) fn test_pair() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }

    pub(crate) fn envelope(pair: &Ed25519KeyPair, key_id: &str, index: &str) -> Vec<u8> {
        let signature = STANDARD.encode(pair.sign(index.as_bytes()).as_ref());
        serde_json::to_vec(&json!({
            "keyId": key_id,
            "algorithm": "ed25519",
            "signature": signature,
            "index": index,
        }))
        .unwrap()
    }

    fn index_text(serial: u64, expires: &str) -> String {
        json!({
            "schemaVersion": 1,
            "serial": serial,
            "issued": "2026-12-01T00:00:00Z",
            "expires": expires,
            "packs": {
                "rasp/strict": [
                    {"version": "1.1.0", "minRasp": "0.1.5", "sha256": "aa", "size": 3, "path": "packs/rasp/strict/1.1.0.json"},
                    {"version": "1.0.0", "minRasp": "0.1.0", "sha256": "bb", "size": 3, "path": "packs/rasp/strict/1.0.0.json"},
                    {"version": "2.0.0", "minRasp": "99.0.0", "sha256": "cc", "size": 3, "path": "packs/rasp/strict/2.0.0.json"}
                ]
            }
        })
        .to_string()
    }

    fn public(pair: &Ed25519KeyPair) -> Vec<u8> {
        pair.public_key().as_ref().to_vec()
    }

    #[test]
    fn a_signed_index_opens_and_picks_the_newest_version_this_rasp_can_read() {
        let pair = test_pair();
        let bytes = envelope(&pair, TEST_KEY_ID, &index_text(5, "2030-01-01T00:00:00Z"));
        let index = open_with(&bytes, Some(public(&pair))).unwrap();
        assert_eq!(index.serial, 5);
        let any = VersionReq::parse("*").unwrap();
        let old = Version::new(0, 1, 4);
        let new = Version::new(0, 1, 5);
        assert_eq!(
            index.pick("rasp/strict", &any, &old).unwrap().version,
            Version::new(1, 0, 0)
        );
        assert_eq!(
            index.pick("rasp/strict", &any, &new).unwrap().version,
            Version::new(1, 1, 0)
        );
        assert!(index.pick("rasp/react", &any, &new).is_none());
        assert!(!index.expired("2029-12-31T00:00:00Z".parse().unwrap()));
        assert!(index.expired("2030-01-01T00:00:00Z".parse().unwrap()));
    }

    #[test]
    fn a_tampered_index_or_an_unknown_key_is_refused() {
        let pair = test_pair();
        let text = index_text(5, "2030-01-01T00:00:00Z");
        let mut tampered: serde_json::Value =
            serde_json::from_slice(&envelope(&pair, TEST_KEY_ID, &text)).unwrap();
        tampered["index"] = json!(text.replace("\"aa\"", "\"ab\""));
        let error = open_with(&serde_json::to_vec(&tampered).unwrap(), Some(public(&pair)))
            .unwrap_err()
            .to_string();
        assert!(error.contains("does not verify"), "{error}");
        let error = open_with(&envelope(&pair, "someone", &text), Some(public(&pair)))
            .unwrap_err()
            .to_string();
        assert!(error.contains("key someone"), "{error}");
        let error = open_with(&envelope(&pair, TEST_KEY_ID, &text), None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("does not trust"), "{error}");
        let mut other: serde_json::Value =
            serde_json::from_slice(&envelope(&pair, TEST_KEY_ID, &text)).unwrap();
        other["algorithm"] = json!("rsa");
        let error = open_with(&serde_json::to_vec(&other).unwrap(), Some(public(&pair)))
            .unwrap_err()
            .to_string();
        assert!(error.contains("not ed25519"), "{error}");
    }

    #[test]
    fn a_newer_index_schema_asks_for_a_newer_rasp() {
        let pair = test_pair();
        let text = json!({"schemaVersion": 2, "serial": 1, "issued": "x", "expires": "2030-01-01T00:00:00Z"}).to_string();
        let error = open_with(&envelope(&pair, TEST_KEY_ID, &text), Some(public(&pair)))
            .unwrap_err()
            .to_string();
        assert!(error.contains("update rasp"), "{error}");
    }

    #[test]
    fn the_built_in_key_is_an_ed25519_key() {
        for (id, pem) in super::KEYS {
            assert_eq!(super::pem_key(pem).unwrap().len(), 32, "{id}");
        }
    }

    #[test]
    fn release_builds_ignore_the_test_hooks() {
        assert_eq!(super::debug_override("PATH", false), None);
        assert!(super::debug_override("PATH", true).is_some());
    }

    #[test]
    fn pack_urls_sit_next_to_the_index() {
        assert_eq!(
            super::entry_url(
                "https://rasp.pulkit.page/doctor/v1/index.json",
                "packs/rasp/strict/1.1.0.json"
            ),
            "https://rasp.pulkit.page/doctor/v1/packs/rasp/strict/1.1.0.json"
        );
    }
}
