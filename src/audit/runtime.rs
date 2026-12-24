use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use etcetera::BaseStrategy as _;
use sha2::{Digest as _, Sha256, Sha512};

use super::config::ChromeSource;
use super::environment;
use crate::output::hex;
use crate::schema::fetch::download;

pub(crate) const CHROME_VERSION: &str = "159.0.8154.107";
pub(crate) const LIGHTHOUSE_VERSION: &str = "13.9.0";
const LIGHTHOUSE_INTEGRITY: &str = "sha512-bMa67zk4q9L+ScKTtCtsIS4WyCkXgmN301fmzcnxajqSAQGhTXs6qvv3fEu2gfcHGqJxk6+NJsPdDxAJrYfiEA==";
const NODE_MINIMUM: (u64, u64) = (22, 19);
const CHROME_SHA256: [(&str, &str); 6] = [
    (
        "linux64",
        "1d9dc38e80e56bf5e2924cb884b0a28323657c10def0a600649c95b48a245fad",
    ),
    (
        "linux-arm64",
        "d7ed30fd4414c0d0dbd05f2b250f741a3cf78905e1785ad7bfac1b1b59c689a7",
    ),
    (
        "mac-arm64",
        "9a9c2cff56c9ffc05461394b616f8783e4fa78fafc8b25a719f73230589dcc89",
    ),
    (
        "mac-x64",
        "f5e2e42b5e6fcf59c18423fbfee617595a105833b563230ba89490f9029c72f4",
    ),
    (
        "win32",
        "6f71610c696be6049b85397175de30ad5850a8f361d79db86a3b6366133913b9",
    ),
    (
        "win64",
        "e0bdeaf6b4a999e5b88e5ca095a3a9f1d936d67def0af2175559b8b3144b0604",
    ),
];
const VERIFIED: &str = ".rasp-verified";
const DOWNLOAD_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Engine {
    Managed { home: PathBuf, node: PathBuf },
    Program(PathBuf),
}

#[derive(Debug, Clone)]
pub(crate) struct Runtime {
    pub(crate) chrome: PathBuf,
    pub(crate) chrome_label: String,
    pub(crate) engine: Engine,
    pub(crate) lighthouse_label: String,
}

impl Runtime {
    pub(crate) fn prepare(source: &ChromeSource, root: &Path) -> Result<Self> {
        let (chrome, chrome_label) = chrome(source, root)?;
        let (engine, lighthouse_label) = lighthouse()?;
        Ok(Self {
            chrome,
            chrome_label,
            engine,
            lighthouse_label,
        })
    }
}

pub(crate) fn cache_root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("RASP_AUDIT_CACHE") {
        return Ok(PathBuf::from(dir));
    }
    let base = etcetera::choose_base_strategy()
        .map_err(|e| anyhow!("cannot find the user cache directory: {e}"))?;
    Ok(base.cache_dir().join("rasp").join("audit"))
}

pub(crate) fn platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("macos", "aarch64") => Some("mac-arm64"),
        ("macos", "x86_64") => Some("mac-x64"),
        ("windows", "x86_64") => Some("win64"),
        ("windows", "x86") => Some("win32"),
        _ => None,
    }
}

fn chrome(source: &ChromeSource, root: &Path) -> Result<(PathBuf, String)> {
    match source {
        ChromeSource::Path(path) => {
            let path = root.join(path);
            if !path.is_file() {
                bail!(
                    "chrome = \"{}\" in [audit.web] does not exist",
                    path.display()
                );
            }
            Ok((path.clone(), path.display().to_string()))
        }
        ChromeSource::System => system_chrome()
            .map(|path| (path.clone(), path.display().to_string()))
            .ok_or_else(|| {
                anyhow!(
                    "no system Chrome found; install Chrome or Chromium, set CHROME_PATH, or use chrome = \"managed\""
                )
            }),
        ChromeSource::Managed => managed_chrome(),
        ChromeSource::Auto => system_chrome().map_or_else(managed_chrome, |path| {
            let label = path.display().to_string();
            Ok((path, label))
        }),
    }
}

fn executable_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .flat_map(|dir| {
            [
                dir.join(name),
                dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
            ]
        })
        .find(|candidate| candidate.is_file())
}

pub(crate) fn system_chrome() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CHROME_PATH").map(PathBuf::from)
        && path.is_file()
    {
        return Some(path);
    }
    let named = [
        "google-chrome-stable",
        "google-chrome",
        "chromium",
        "chromium-browser",
        "chrome",
    ]
    .into_iter()
    .find_map(executable_in_path);
    if named.is_some() {
        return named;
    }
    let mut fixed = vec![
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"),
    ];
    for variable in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(variable) {
            fixed.push(
                PathBuf::from(base)
                    .join("Google")
                    .join("Chrome")
                    .join("Application")
                    .join("chrome.exe"),
            );
        }
    }
    fixed.into_iter().find(|path| path.is_file())
}

fn notice(text: &str) {
    let mut err = std::io::stderr().lock();
    drop(writeln!(err, "{text}"));
}

pub(crate) fn verify_sha256(bytes: &[u8], expected: &str) -> Result<()> {
    let actual = hex(&Sha256::digest(bytes));
    if actual != expected {
        bail!(
            "checksum mismatch: expected sha256 {expected}, got {actual}; the download is corrupt or was tampered with"
        );
    }
    Ok(())
}

pub(crate) fn verify_integrity(bytes: &[u8], integrity: &str) -> Result<()> {
    let expected = integrity
        .strip_prefix("sha512-")
        .ok_or_else(|| anyhow!("unsupported integrity `{integrity}`"))?;
    let actual = base64::engine::general_purpose::STANDARD.encode(Sha512::digest(bytes));
    if actual != expected {
        bail!(
            "integrity mismatch: expected sha512-{expected}, got sha512-{actual}; the download is corrupt or was tampered with"
        );
    }
    Ok(())
}

fn fresh_dir(dir: &Path) -> Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).with_context(|| format!("cannot clear {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))
}

fn managed_chrome() -> Result<(PathBuf, String)> {
    let platform = platform().ok_or_else(|| {
        anyhow!(
            "Chrome for Testing has no build for {} {}; install Chrome and set chrome = \"system\"",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    let expected = CHROME_SHA256
        .iter()
        .find(|(name, _)| *name == platform)
        .map(|(_, sha)| *sha)
        .ok_or_else(|| anyhow!("no pinned checksum for {platform}"))?;
    let dir = cache_root()?.join(format!("chrome-headless-shell-{CHROME_VERSION}-{platform}"));
    let executable = dir
        .join(format!("chrome-headless-shell-{platform}"))
        .join(format!(
            "chrome-headless-shell{}",
            std::env::consts::EXE_SUFFIX
        ));
    let label = format!("Chrome for Testing {CHROME_VERSION} ({platform}, managed)");
    if dir.join(VERIFIED).is_file() && executable.is_file() {
        return Ok((executable, label));
    }
    let url = format!(
        "https://storage.googleapis.com/chrome-for-testing-public/{CHROME_VERSION}/{platform}/chrome-headless-shell-{platform}.zip"
    );
    notice(&format!(
        "rasp audit: downloading Chrome for Testing {CHROME_VERSION} for {platform}"
    ));
    let bytes = download(
        &format!("Chrome for Testing {CHROME_VERSION}"),
        &url,
        DOWNLOAD_LIMIT,
    )?;
    verify_sha256(&bytes, expected)?;
    fresh_dir(&dir)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .context("the Chrome for Testing download is not a zip archive")?;
    archive
        .extract(&dir)
        .with_context(|| format!("cannot unpack Chrome into {}", dir.display()))?;
    if !executable.is_file() {
        bail!(
            "the Chrome for Testing archive has no {}",
            executable.display()
        );
    }
    std::fs::write(dir.join(VERIFIED), expected)?;
    Ok((executable, label))
}

fn parse_node_version(text: &str) -> Option<(u64, u64)> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

const fn npm() -> &'static str {
    if cfg!(windows) { "npm.cmd" } else { "npm" }
}

fn lighthouse() -> Result<(Engine, String)> {
    if let Some(custom) = std::env::var_os("RASP_LIGHTHOUSE") {
        let program = PathBuf::from(custom);
        let label = format!("Lighthouse from {}", program.display());
        return Ok((Engine::Program(program), label));
    }
    let mut command = Command::new("node");
    _ = command.args(["--print", "process.version + '\\n' + process.execPath"]);
    environment::clean(&mut command);
    let output = command.output().map_err(|_| {
        anyhow!(
            "Lighthouse needs Node.js {}.{} or newer on PATH; install it from https://nodejs.org",
            NODE_MINIMUM.0,
            NODE_MINIMUM.1
        )
    })?;
    let said = String::from_utf8_lossy(&output.stdout);
    let (version, node) = said
        .trim()
        .split_once('\n')
        .unwrap_or_else(|| (said.trim(), "node"));
    if parse_node_version(version).is_none_or(|found| found < NODE_MINIMUM) {
        bail!(
            "Lighthouse {LIGHTHOUSE_VERSION} needs Node.js {}.{} or newer, found {version}",
            NODE_MINIMUM.0,
            NODE_MINIMUM.1
        );
    }
    let dir = cache_root()?.join(format!("lighthouse-{LIGHTHOUSE_VERSION}"));
    let entry = dir
        .join("node_modules")
        .join("lighthouse")
        .join("core")
        .join("index.js");
    let label = format!("Lighthouse {LIGHTHOUSE_VERSION} (managed)");
    if !(dir.join(VERIFIED).is_file() && entry.is_file()) {
        install_lighthouse(&dir)?;
    }
    let node = PathBuf::from(node.trim());
    Ok((Engine::Managed { home: dir, node }, label))
}

fn install_lighthouse(dir: &Path) -> Result<()> {
    notice(&format!(
        "rasp audit: installing Lighthouse {LIGHTHOUSE_VERSION} into {}",
        dir.display()
    ));
    let url =
        format!("https://registry.npmjs.org/lighthouse/-/lighthouse-{LIGHTHOUSE_VERSION}.tgz");
    let bytes = download(
        &format!("Lighthouse {LIGHTHOUSE_VERSION}"),
        &url,
        DOWNLOAD_LIMIT,
    )?;
    verify_integrity(&bytes, LIGHTHOUSE_INTEGRITY)?;
    fresh_dir(dir)?;
    let tarball = format!("lighthouse-{LIGHTHOUSE_VERSION}.tgz");
    std::fs::write(dir.join(&tarball), bytes)?;
    std::fs::write(
        dir.join("package.json"),
        "{\"name\":\"rasp-lighthouse\",\"private\":true}\n",
    )?;
    let mut command = Command::new(npm());
    environment::clean_for_npm(&mut command);
    let output = command
        .args([
            "install",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            "--omit=dev",
            "--loglevel=error",
        ])
        .arg(format!("./{tarball}"))
        .current_dir(dir)
        .output()
        .map_err(|_| anyhow!("npm is not on PATH; install Node.js to fetch Lighthouse"))?;
    if !output.status.success() {
        bail!(
            "npm install of Lighthouse {LIGHTHOUSE_VERSION} failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    std::fs::write(dir.join(VERIFIED), LIGHTHOUSE_INTEGRITY)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CHROME_SHA256, parse_node_version, platform, verify_integrity, verify_sha256};

    #[test]
    fn checksums_catch_tampering() {
        let sha = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        verify_sha256(b"hello", sha).unwrap();
        assert!(verify_sha256(b"hellO", sha).is_err(), "sha256");
        let integrity = "sha512-m3HSJL1i83hdltRq0+o9czGb+8KJDKra4t/3JRlnPKcjI8PZm6XBHXx6zG4UuMXaDEZjR1wuXDre9G9zvN7AQw==";
        verify_integrity(b"hello", integrity).unwrap();
        assert!(verify_integrity(b"world", integrity).is_err(), "sha512");
    }

    #[test]
    fn node_versions_and_platforms() {
        assert_eq!(parse_node_version("v24.1.0"), Some((24, 1)), "node");
        assert!(parse_node_version("v22.18.0").unwrap() < (22, 19), "old");
        if let Some(name) = platform() {
            assert!(CHROME_SHA256.iter().any(|(p, _)| *p == name), "{name}");
        }
    }
}
