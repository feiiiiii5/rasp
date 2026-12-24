use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::hooks::git;

const UNREADABLE: &str = "warning: could not open directory '";

pub(crate) struct Untracked {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) unreadable: Vec<PathBuf>,
}

pub(crate) fn staged(top: &Path) -> Result<HashSet<PathBuf>> {
    Ok(within_reach(staged_files(top)?))
}

pub(crate) fn staged_files(top: &Path) -> Result<Vec<PathBuf>> {
    files(
        top,
        &["diff", "-z", "--cached", "--name-only", "--diff-filter=d"],
    )
}

pub(crate) fn changed(top: &Path, base: &str) -> Result<HashSet<PathBuf>> {
    let mut files: Vec<PathBuf> = match compare(top, base, "--name-status")? {
        Compared::With(items) => items
            .as_chunks()
            .0
            .iter()
            .map(|[status, name]| (status, top.join(name)))
            .filter(|(status, path)| status.as_os_str() != "D" || is_out_of_reach(path))
            .map(|(_, path)| path)
            .collect(),
        Compared::NoCommitYet(files) => files,
    };
    let new = untracked(top)?;
    files.extend(new.files);
    files.extend(new.unreadable);
    Ok(within_reach(files))
}

pub(crate) fn touched(top: &Path, base: &str) -> Result<Vec<PathBuf>> {
    Ok(match compare(top, base, "--name-only")? {
        Compared::With(items) => items.iter().map(|name| top.join(name)).collect(),
        Compared::NoCommitYet(files) => files,
    })
}

enum Compared {
    With(Vec<PathBuf>),
    NoCommitYet(Vec<PathBuf>),
}

fn compare(top: &Path, base: &str, form: &str) -> Result<Compared> {
    if base.starts_with('-') {
        bail!("`{base}` is not a git revision to compare with");
    }
    match git::output(top, &["diff", "-z", form, "--no-renames", base, "--"]) {
        Ok(found) => Ok(Compared::With(items(&found))),
        Err(_)
            if matches!(base, "HEAD" | "@")
                && !git::succeeds(top, &["rev-parse", "-q", "--verify", "HEAD"]) =>
        {
            Ok(Compared::NoCommitYet(files(
                top,
                &["ls-files", "-z", "--cached"],
            )?))
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn untracked(top: &Path) -> Result<Untracked> {
    let found = git::answer(top, &["ls-files", "-z", "--others", "--exclude-standard"])?;
    let unreadable = String::from_utf8_lossy(&found.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix(UNREADABLE)?.rsplit_once("': "))
        .map(|(folder, _)| nearest(&top.join(folder)))
        .collect();
    Ok(Untracked {
        files: items(&found.stdout)
            .iter()
            .map(|name| top.join(name))
            .collect(),
        unreadable,
    })
}

fn files(top: &Path, args: &[&str]) -> Result<Vec<PathBuf>> {
    let found = git::output(top, args)?;
    Ok(items(&found).iter().map(|name| top.join(name)).collect())
}

fn items(found: &[u8]) -> Vec<PathBuf> {
    found
        .split(|byte| *byte == 0)
        .filter(|item| !item.is_empty())
        .map(git::name)
        .collect()
}

pub(crate) fn within_reach(paths: impl IntoIterator<Item = PathBuf>) -> HashSet<PathBuf> {
    paths
        .into_iter()
        .filter_map(|path| match path.canonicalize() {
            Ok(real) => Some(real),
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {
                Some(path.components().collect())
            }
            Err(_) => None,
        })
        .collect()
}

fn nearest(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .find(|above| above.symlink_metadata().is_ok())
        .unwrap_or(folder)
        .to_path_buf()
}

pub(crate) fn can_reach(root: &Path, path: &Path) -> bool {
    match path.metadata() {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            let closed = path
                .ancestors()
                .skip(1)
                .take_while(|folder| folder.read_dir().is_err())
                .last();
            if path.starts_with(root) {
                crate::skipped::report(closed.unwrap_or(path), &error);
            }
            false
        }
        _ => true,
    }
}

pub(crate) fn is_out_of_reach(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|error| error.kind() == ErrorKind::PermissionDenied)
}
