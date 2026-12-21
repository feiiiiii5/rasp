use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::index::{self, Index};
use crate::schema::fetch::Timeouts;

const INDEX_LIMIT: u64 = 1 << 20;

const INDEX_TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_secs(10),
    response: Duration::from_secs(20),
    stall: Duration::from_secs(20),
    total: Duration::from_secs(60),
    backoff: &[Duration::from_secs(1), Duration::from_secs(3)],
};

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    crate::output::hex(&Sha256::digest(bytes))
}

pub(crate) fn warn(message: &str) {
    drop(writeln!(std::io::stderr().lock(), "rasp doctor: {message}"));
}

#[derive(Debug, Clone)]
pub(crate) struct Store {
    dir: PathBuf,
    pub(crate) offline: bool,
    pub(crate) url: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Meta {
    etag: Option<String>,
    serial: u64,
    checked: Option<String>,
}

fn write_atomic(dir: &Path, file: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("cannot write in {}", dir.display()))?;
    temp.write_all(bytes)?;
    drop(
        temp.persist(file)
            .with_context(|| format!("cannot write {}", file.display()))?,
    );
    Ok(())
}

enum Answer {
    Unchanged,
    Fresh {
        bytes: Vec<u8>,
        etag: Option<String>,
    },
}

fn request(agent: &ureq::Agent, url: &str, etag: Option<&str>) -> Result<Answer, ureq::Error> {
    let mut call = agent.get(url);
    if let Some(etag) = etag {
        call = call.header("If-None-Match", etag);
    }
    let mut response = call.call()?;
    if response.status() == 304 {
        return Ok(Answer::Unchanged);
    }
    let etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = response
        .body_mut()
        .with_config()
        .limit(INDEX_LIMIT)
        .read_to_vec()?;
    Ok(Answer::Fresh { bytes, etag })
}

fn fetch_index(url: &str, etag: Option<&str>) -> Result<Answer> {
    let agent = crate::schema::fetch::download_agent(&INDEX_TIMEOUTS);
    let mut attempt = 0;
    loop {
        match request(&agent, url, etag) {
            Ok(answer) => return Ok(answer),
            Err(error) => {
                let pause = INDEX_TIMEOUTS
                    .backoff
                    .get(attempt)
                    .filter(|_| crate::schema::fetch::transient(&error));
                let Some(pause) = pause else {
                    return Err(anyhow::Error::new(error)
                        .context(format!("cannot fetch the pack index from {url}")));
                };
                attempt += 1;
                std::thread::sleep(*pause);
            }
        }
    }
}

impl Store {
    pub(crate) fn new() -> Result<Self> {
        let home = std::env::var_os("RASP_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|home| home.join(".rasp")))
            .context("cannot find the home folder for the pack cache; set RASP_HOME")?;
        Ok(Self {
            dir: home.join("packs"),
            offline: std::env::var_os("RASP_OFFLINE").is_some_and(|value| !value.is_empty()),
            url: index::index_url(),
        })
    }

    fn body_path(&self, sha: &str) -> PathBuf {
        self.dir.join("sha256").join(format!("{sha}.json"))
    }

    pub(crate) fn cached_body(&self, sha: &str) -> Option<Vec<u8>> {
        let path = self.body_path(sha);
        let bytes = std::fs::read(&path).ok()?;
        if sha256_hex(&bytes) == sha {
            return Some(bytes);
        }
        warn(&format!(
            "{} does not match its hash, so it was removed from the pack cache",
            path.display()
        ));
        drop(std::fs::remove_file(&path));
        None
    }

    fn signature_path(&self, sha: &str) -> PathBuf {
        self.dir.join("sha256").join(format!("{sha}.sig"))
    }

    pub(crate) fn raw_body(&self, sha: &str) -> Option<Vec<u8>> {
        std::fs::read(self.body_path(sha)).ok()
    }

    pub(crate) fn body_file(&self, sha: &str) -> PathBuf {
        self.body_path(sha)
    }

    pub(crate) fn cached_signature(&self, sha: &str) -> Option<Vec<u8>> {
        std::fs::read(self.signature_path(sha)).ok()
    }

    pub(crate) fn keep_signature(&self, sha: &str, bytes: &[u8]) -> Result<()> {
        write_atomic(&self.dir.join("sha256"), &self.signature_path(sha), bytes)
    }

    pub(crate) fn remote_body(
        &self,
        url: &str,
        sha: &str,
        token: Option<&super::remote::Token>,
    ) -> Result<Vec<u8>> {
        if let Some(bytes) = self.cached_body(sha) {
            return Ok(bytes);
        }
        if self.offline {
            bail!("it is not in the pack cache and RASP_OFFLINE is set");
        }
        let bytes = super::remote::download(url, token)?;
        if sha256_hex(&bytes) != sha {
            bail!(
                "its host now serves bytes whose sha256 differs from the lock, so rasp refuses them; run rasp doctor update to review the change"
            );
        }
        self.keep(sha, &bytes)?;
        Ok(bytes)
    }

    pub(crate) fn keep(&self, sha: &str, bytes: &[u8]) -> Result<()> {
        if self.cached_body(sha).is_none() {
            write_atomic(&self.dir.join("sha256"), &self.body_path(sha), bytes)?;
        }
        Ok(())
    }

    pub(crate) fn body(&self, url: &str, sha: &str, size: Option<u64>) -> Result<Vec<u8>> {
        if let Some(bytes) = self.cached_body(sha) {
            return Ok(bytes);
        }
        if self.offline {
            bail!("it is not in the pack cache and RASP_OFFLINE is set");
        }
        let limit = size.map_or(INDEX_LIMIT * 4, |size| size.saturating_add(1));
        let bytes = crate::schema::fetch::download("a doctor pack", url, limit)?;
        if let Some(size) = size
            && u64::try_from(bytes.len()).ok() != Some(size)
        {
            bail!("{url} is {} bytes, but the index says {size}", bytes.len());
        }
        if sha256_hex(&bytes) != sha {
            bail!("{url} does not match the sha256 rasp expected, so rasp refuses it");
        }
        self.keep(sha, &bytes)?;
        Ok(bytes)
    }

    pub(crate) fn cached_index(&self) -> Option<Index> {
        let bytes = std::fs::read(self.dir.join("index.json")).ok()?;
        index::open(&bytes).ok()
    }

    fn meta(&self) -> Meta {
        std::fs::read(self.dir.join("index.meta"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn refresh(&self) -> Result<Index> {
        if self.offline {
            bail!("rasp doctor update needs the network, and RASP_OFFLINE is set");
        }
        let cached = self.cached_index();
        let meta = self.meta();
        let seen = cached
            .as_ref()
            .map_or(meta.serial, |index| index.serial.max(meta.serial));
        let etag = cached.as_ref().and(meta.etag.as_deref());
        let (index, etag) = match fetch_index(&self.url, etag)? {
            Answer::Unchanged => (
                cached.context("the pack index answered 304, but no index is cached")?,
                meta.etag,
            ),
            Answer::Fresh { bytes, etag } => {
                let index = index::open(&bytes)?;
                if index.serial < seen {
                    bail!(
                        "the pack index has serial {}, older than the {seen} rasp already saw, so rasp refuses it",
                        index.serial
                    );
                }
                write_atomic(&self.dir, &self.dir.join("index.json"), &bytes)?;
                (index, etag)
            }
        };
        let meta = Meta {
            etag,
            serial: index.serial.max(seen),
            checked: Some(jiff::Timestamp::now().to_string()),
        };
        write_atomic(
            &self.dir,
            &self.dir.join("index.meta"),
            &serde_json::to_vec(&meta)?,
        )?;
        Ok(index)
    }
}

#[cfg(test)]
mod tests {
    use super::{Store, sha256_hex};

    fn store(dir: &std::path::Path) -> Store {
        Store {
            dir: dir.join("packs"),
            offline: true,
            url: "http://127.0.0.1:9/index.json".to_owned(),
        }
    }

    #[test]
    fn cached_bodies_are_checked_against_their_hash() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let body = b"{\"name\":\"rasp/strict\"}\n";
        let sha = sha256_hex(body);
        store.keep(&sha, body).unwrap();
        assert_eq!(store.cached_body(&sha).unwrap(), body);
        std::fs::write(store.body_path(&sha), b"{\"name\":\"evil\"}\n").unwrap();
        assert!(store.cached_body(&sha).is_none());
        assert!(!store.body_path(&sha).exists());
    }

    #[test]
    fn offline_a_missing_body_is_an_error_and_refresh_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let error = store
            .body("http://127.0.0.1:9/x.json", "00", None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("RASP_OFFLINE"), "{error}");
        assert!(
            store
                .refresh()
                .unwrap_err()
                .to_string()
                .contains("RASP_OFFLINE")
        );
    }
}
