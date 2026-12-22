use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

pub(crate) fn output(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new("git")
        .arg("--literal-pathspecs")
        .args(args)
        .current_dir(dir)
        .output()
        .context("cannot run git")?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}

pub(crate) fn merge(dir: &Path, [ours, base, theirs]: [&Path; 3]) -> Result<Vec<u8>> {
    let sides = [ours, base, theirs].map(Path::as_os_str);
    let out = Command::new("git")
        .args(["merge-file", "--quiet", "--stdout"].map(OsStr::new))
        .args(sides)
        .current_dir(dir)
        .output()
        .context("cannot run git")?;
    if !out.status.success() {
        bail!("the edits touch the same lines");
    }
    Ok(out.stdout)
}

pub(crate) fn text(dir: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&output(dir, args)?)
        .trim()
        .to_owned())
}

pub(crate) fn succeeds(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub(crate) fn paths(dir: &Path, args: &[&str]) -> Result<Vec<String>> {
    Ok(output(dir, args)?
        .split(|b| *b == 0)
        .filter(|item| !item.is_empty())
        .map(|item| String::from_utf8_lossy(item).into_owned())
        .collect())
}

pub(crate) fn toplevel(dir: &Path) -> Result<PathBuf> {
    let top = text(dir, &["rev-parse", "--show-toplevel"])
        .map_err(|_| anyhow::anyhow!("not inside a git work tree"))?;
    Ok(PathBuf::from(top))
}

pub(crate) fn git_path(top: &Path, name: &str) -> Result<PathBuf> {
    let path = PathBuf::from(text(top, &["rev-parse", "--git-path", name])?);
    Ok(if path.is_absolute() {
        path
    } else {
        top.join(path)
    })
}

pub(crate) fn hooks_dir(top: &Path) -> Result<PathBuf> {
    git_path(top, "hooks")
}

pub(crate) fn config(top: &Path, key: &str) -> Option<String> {
    text(top, &["config", "--get", key])
        .ok()
        .filter(|value| !value.is_empty())
}
