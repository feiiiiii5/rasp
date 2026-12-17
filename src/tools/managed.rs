use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context as _, Result, bail};
use etcetera::BaseStrategy as _;
use sha2::{Digest as _, Sha256};

use crate::output::hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Archive {
    Raw,
    TarGz,
    Zip,
}

#[derive(Debug)]
pub(crate) struct Asset {
    pub(crate) target: &'static str,
    pub(crate) url: &'static str,
    pub(crate) sha256: &'static str,
    pub(crate) archive: Archive,
    pub(crate) member: &'static str,
}

#[derive(Debug)]
pub(crate) struct Tool {
    pub(crate) name: &'static str,
    pub(crate) version: &'static str,
    pub(crate) env: &'static str,
    pub(crate) assets: &'static [Asset],
}

pub(crate) fn target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

fn tools_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("RASP_TOOLS_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let base = etcetera::choose_base_strategy().context("cannot find the user cache directory")?;
    Ok(base.cache_dir().join("rasp").join("tools"))
}

fn executable(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

impl Tool {
    pub(crate) fn installed_path(&self) -> Result<PathBuf> {
        Ok(tools_dir()?
            .join(format!("{}-{}", self.name, self.version))
            .join(executable(self.name)))
    }

    fn asset(&self) -> Result<&'static Asset> {
        let target = target();
        self.assets
            .iter()
            .find(|asset| asset.target == target)
            .with_context(|| {
                format!(
                    "{} {} has no official build for {target}; set {} to a local binary",
                    self.name, self.version, self.env
                )
            })
    }

    pub(crate) fn binary(&self) -> Result<PathBuf> {
        static INSTALL: Mutex<()> = Mutex::new(());
        if let Some(path) = std::env::var_os(self.env) {
            return Ok(PathBuf::from(path));
        }
        let path = self.installed_path()?;
        if path.is_file() {
            return Ok(path);
        }
        let guard = INSTALL.lock().unwrap_or_else(PoisonError::into_inner);
        if !path.is_file() {
            self.install(&path)?;
        }
        drop(guard);
        Ok(path)
    }

    fn install(&self, path: &Path) -> Result<()> {
        if std::env::var_os("RASP_OFFLINE").is_some() {
            bail!(
                "{} {} is not installed and RASP_OFFLINE is set",
                self.name,
                self.version
            );
        }
        let asset = self.asset()?;
        let bytes = download(asset.url)?;
        let digest = hex(&Sha256::digest(&bytes));
        if digest != asset.sha256 {
            bail!(
                "checksum mismatch for {}: expected {}, got {digest}",
                asset.url,
                asset.sha256
            );
        }
        let binary = extract(&bytes, asset)?;
        let dir = path.parent().context("tool path has no parent")?;
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let staging = dir.join(format!(".{}.{}.tmp", self.name, std::process::id()));
        std::fs::write(&staging, binary)
            .with_context(|| format!("cannot write {}", staging.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
        }
        let installed = std::fs::hard_link(&staging, path).or_else(|error| {
            if path.is_file() {
                Ok(())
            } else {
                std::fs::rename(&staging, path).map_err(|_| error)
            }
        });
        drop(std::fs::remove_file(&staging));
        installed.with_context(|| format!("cannot install {}", path.display()))
    }
}

fn download(url: &str) -> Result<Vec<u8>> {
    crate::schema::fetch::download(url, 512 * 1024 * 1024)
}

fn extract(bytes: &[u8], asset: &Asset) -> Result<Vec<u8>> {
    match asset.archive {
        Archive::Raw => Ok(bytes.to_vec()),
        Archive::TarGz => {
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
            for entry in archive.entries()? {
                let mut entry = entry?;
                if entry.path()?.to_string_lossy() == asset.member {
                    let mut out = Vec::new();
                    _ = entry.read_to_end(&mut out)?;
                    return Ok(out);
                }
            }
            bail!("{} is missing from {}", asset.member, asset.url)
        }
        Archive::Zip => {
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
            let mut file = archive
                .by_name(asset.member)
                .with_context(|| format!("{} is missing from {}", asset.member, asset.url))?;
            let mut out = Vec::new();
            _ = file.read_to_end(&mut out)?;
            Ok(out)
        }
    }
}
