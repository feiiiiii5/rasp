use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context as _, Result, bail};

fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    _ = command.current_dir(dir).env("LC_ALL", "C");
    for name in ["GIT_DIR", "GIT_WORK_TREE"] {
        if let Some(path) = std::env::var_os(name).filter(|path| !path.is_empty())
            && let Ok(path) = std::path::absolute(path)
        {
            _ = command.env(name, path);
        }
    }
    command
}

fn own_repository(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let found = git(dir)
        .args(["rev-parse", "--absolute-git-dir", "--show-toplevel"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .ok()
        .filter(|found| found.status.success())?;
    let mut lines = found.stdout.split(|byte| *byte == b'\n').map(name);
    Some((lines.next()?.canonicalize().ok()?, lines.next()?))
}

pub(crate) fn is_elsewhere(top: &Path, entries: &HashMap<PathBuf, Entry>) -> bool {
    let Some(named) = std::env::var_os("GIT_DIR") else {
        return false;
    };
    let own = own_repository(top)
        .map(|(repository, folder)| (repository, folder.canonicalize().unwrap_or(folder)));
    let same = |found: &Path| {
        Path::new(&named)
            .canonicalize()
            .is_ok_and(|named| named == found)
    };
    if own
        .as_ref()
        .is_some_and(|(repository, folder)| same(repository) && folder == top)
    {
        return false;
    }
    let (mut here, mut seen) = (0_usize, 0_usize);
    for (file, _) in entries.iter().filter(|(_, entry)| !entry.absent_on_purpose) {
        seen += 1;
        here += usize::from(file.symlink_metadata().is_ok());
    }
    let owned_by_another =
        own.is_some_and(|(repository, folder)| !same(&repository) && top.starts_with(folder));
    if owned_by_another {
        here < seen
    } else {
        here * 2 < seen
    }
}

pub(crate) fn output<S: AsRef<OsStr>>(dir: &Path, args: &[S]) -> Result<Vec<u8>> {
    Ok(answer(dir, args)?.stdout)
}

pub(crate) fn answer<S: AsRef<OsStr>>(dir: &Path, args: &[S]) -> Result<Output> {
    let out = git(dir)
        .arg("--literal-pathspecs")
        .args(args)
        .output()
        .context("cannot run git")?;
    if !out.status.success() {
        let args: Vec<_> = args
            .iter()
            .map(|arg| arg.as_ref().to_string_lossy())
            .collect();
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out)
}

pub(crate) fn merge(dir: &Path, [ours, base, theirs]: [&Path; 3]) -> Result<Vec<u8>> {
    let sides = [ours, base, theirs].map(Path::as_os_str);
    let out = git(dir)
        .args(["merge-file", "--quiet", "--stdout"])
        .args(sides)
        .output()
        .context("cannot run git")?;
    if !out.status.success() {
        bail!("the edits touch the same lines");
    }
    Ok(out.stdout)
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Entry {
    pub(crate) absent_on_purpose: bool,
    pub(crate) regular: bool,
}

pub(crate) fn index(top: &Path) -> Result<HashMap<PathBuf, Entry>> {
    Ok(output(top, &["ls-files", "-z", "-v", "-s"])?
        .split(|byte| *byte == 0)
        .filter_map(|line| {
            let tab = line.iter().position(|byte| *byte == b'\t')?;
            let (head, path) = line.split_at_checked(tab)?;
            let entry = Entry {
                absent_on_purpose: !head.starts_with(b"H "),
                regular: head.get(2..).is_some_and(|mode| mode.starts_with(b"100")),
            };
            Some((top.join(name(path.get(1..)?)), entry))
        })
        .collect())
}

pub(crate) fn staged(top: &Path, file: &Path) -> Result<Vec<u8>> {
    let mut object = OsString::from(":0:");
    object.push(crate::slash::path_buf(inside(top, file)));
    output(top, &[OsStr::new("cat-file"), OsStr::new("blob"), &object])
}

pub(crate) fn ignored_or_filtered(top: &Path, file: &Path) -> Result<bool> {
    let file = inside(top, file).as_os_str();
    let ignored = git(top)
        .args(["check-ignore", "-q", "--no-index", "--"])
        .arg(Path::new(".").join(file))
        .env_remove("GIT_LITERAL_PATHSPECS")
        .stderr(std::process::Stdio::null())
        .status()
        .context("cannot run git")?;
    let named = ["filter", "working-tree-encoding"].map(OsStr::new);
    let attributes = output(
        top,
        &[
            OsStr::new("check-attr"),
            OsStr::new("-z"),
            named[0],
            named[1],
            OsStr::new("--"),
            file,
        ],
    )?;
    Ok(ignored.success()
        || attributes
            .split(|byte| *byte == 0)
            .skip(2)
            .step_by(3)
            .any(|value| !matches!(value, b"unspecified" | b"unset")))
}

fn inside<'a>(top: &Path, file: &'a Path) -> &'a Path {
    file.strip_prefix(top).unwrap_or(file)
}

pub(crate) fn work_tree(dir: &Path) -> Result<PathBuf> {
    let plain = || {
        let top = output(dir, &["rev-parse", "--show-toplevel"])?;
        Ok(name(top.strip_suffix(b"\n").unwrap_or(&top)))
    };
    let Some(repository) = std::env::var_os("GIT_DIR") else {
        return plain();
    };
    if std::env::var_os("GIT_WORK_TREE").is_some() {
        return plain();
    }
    match own_repository(dir) {
        Some((own, top))
            if Path::new(&repository)
                .canonicalize()
                .is_ok_and(|named| named == own) =>
        {
            Ok(top)
        }
        _ => plain(),
    }
}

pub(crate) fn text(dir: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&output(dir, args)?)
        .trim()
        .to_owned())
}

pub(crate) fn succeeds(dir: &Path, args: &[&str]) -> bool {
    git(dir)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
pub(crate) fn name(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
pub(crate) fn name(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

pub(crate) fn paths(dir: &Path, args: &[&str]) -> Result<Vec<String>> {
    Ok(output(dir, args)?
        .split(|b| *b == 0)
        .filter(|item| !item.is_empty())
        .map(|item| String::from_utf8_lossy(item).into_owned())
        .collect())
}

pub(crate) fn toplevel(dir: &Path) -> Result<PathBuf> {
    work_tree(dir).map_err(|error| {
        if format!("{error:#}").contains("not a git repository") {
            anyhow::anyhow!("not inside a git work tree")
        } else {
            error
        }
    })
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
