use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

pub(crate) const PATH: &str = ".rasp/doctor.lock";

pub(crate) const LOCAL_SIGNER: &str = "local";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lock {
    pub(crate) version: u32,
    #[serde(default, rename = "pack")]
    pub(crate) packs: Vec<Locked>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Locked {
    pub(crate) spec: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) url: String,
    pub(crate) sha256: String,
    pub(crate) signer: String,
}

impl Lock {
    pub(crate) const fn new(packs: Vec<Locked>) -> Self {
        Self { version: 1, packs }
    }

    pub(crate) fn find(&self, spec: &str) -> Option<&Locked> {
        self.packs.iter().find(|locked| locked.spec == spec)
    }
}

pub(crate) fn read(root: &Path) -> Result<Option<Lock>> {
    let path = root.join(PATH);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot read {}", path.display()));
        }
    };
    let lock: Lock =
        toml::from_str(&text).with_context(|| format!("{PATH} is not a valid lock"))?;
    if lock.version != 1 {
        bail!(
            "{PATH} has version {}; this rasp reads version 1, so update rasp",
            lock.version
        );
    }
    Ok(Some(lock))
}

pub(crate) fn render(lock: &Lock) -> Result<String> {
    Ok(toml::to_string(lock)?)
}

pub(crate) fn write(root: &Path, lock: &Lock) -> Result<()> {
    let path = root.join(PATH);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    crate::write::replace(&path, render(lock)?)
        .with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{Lock, Locked, read, write};

    #[test]
    fn the_lock_round_trips_as_toml_with_one_table_per_pack() {
        let dir = tempfile::tempdir().unwrap();
        let lock = Lock::new(vec![Locked {
            spec: "rasp/strict@^1".to_owned(),
            name: "rasp/strict".to_owned(),
            version: "1.1.0".to_owned(),
            url: "https://rasp.pulkit.page/doctor/v1/packs/rasp/strict/1.1.0.json".to_owned(),
            sha256: "ab".to_owned(),
            signer: "rasp-2026".to_owned(),
        }]);
        write(dir.path(), &lock).unwrap();
        let text = std::fs::read_to_string(dir.path().join(super::PATH)).unwrap();
        assert!(text.starts_with("version = 1\n"), "{text}");
        assert!(
            text.contains("[[pack]]\nspec = \"rasp/strict@^1\""),
            "{text}"
        );
        assert_eq!(read(dir.path()).unwrap(), Some(lock));
        assert_eq!(read(&dir.path().join("missing")).unwrap(), None);
    }

    #[test]
    fn a_newer_lock_version_asks_for_a_newer_rasp() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".rasp")).unwrap();
        std::fs::write(dir.path().join(super::PATH), "version = 2\n").unwrap();
        let error = read(dir.path()).unwrap_err().to_string();
        assert!(error.contains("update rasp"), "{error}");
    }
}
