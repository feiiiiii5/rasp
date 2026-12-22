use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail};

use super::report::Finding;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Commit {
    pub(crate) name: String,
    pub(crate) sha: String,
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .context("cannot run git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn commit(dir: &Path, reference: &str) -> Result<String> {
    git(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{reference}^{{commit}}"),
        ],
    )
    .with_context(|| format!("{reference} is not a commit in this repository"))
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

pub(crate) fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

pub(crate) fn resolve(root: &Path, explicit: Option<&str>) -> Result<Commit> {
    if let Some(reference) = explicit {
        return Ok(Commit {
            name: reference.to_owned(),
            sha: commit(root, reference)?,
        });
    }
    let branch = env("GITHUB_BASE_REF");
    let name = branch.clone().unwrap_or_else(|| "base".to_owned());
    let pull_request =
        env("GITHUB_EVENT_NAME").is_some_and(|event| event.starts_with("pull_request"));
    let parents = git(
        root,
        &["rev-list", "--parents", "--max-count=1", "HEAD", "--"],
    )?;
    if pull_request && parents.split_whitespace().count() == 3 {
        return Ok(Commit {
            name,
            sha: commit(root, "HEAD^1")?,
        });
    }
    if let Some(branch) = branch {
        let sha =
            git(root, &["merge-base", "HEAD", &format!("origin/{branch}")]).with_context(|| {
                format!("cannot find where HEAD left origin/{branch}; fetch more history")
            })?;
        return Ok(Commit { name, sha });
    }
    bail!("no base commit: pass --base REF, or run on a pull request")
}

pub(crate) struct Tree {
    _dir: tempfile::TempDir,
    pub(crate) root: PathBuf,
}

fn renames(top: &Path, sha: &str) -> Result<Vec<(String, String)>> {
    let listing = git(
        top,
        &["diff", "-M", "--name-status", "-z", sha, "HEAD", "--"],
    )?;
    let mut fields = listing.split('\0');
    let mut moved = Vec::new();
    while let Some(status) = fields.next() {
        if status.is_empty() {
            continue;
        }
        let first = fields.next().unwrap_or_default();
        if status.starts_with('R') || status.starts_with('C') {
            let second = fields.next().unwrap_or_default();
            if status.starts_with('R') {
                moved.push((first.to_owned(), second.to_owned()));
            }
        }
    }
    Ok(moved)
}

fn extract(top: &Path, sha: &str, into: &Path) -> Result<()> {
    let mut child = Command::new("git")
        .args(["archive", "--format=tar", sha])
        .current_dir(top)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("cannot run git archive")?;
    let stdout = child.stdout.take().context("git archive has no output")?;
    let unpacked = tar::Archive::new(stdout).unpack(into);
    let status = child.wait()?;
    unpacked.context("cannot unpack the base commit")?;
    if !status.success() {
        bail!("git archive {} failed", short(sha));
    }
    Ok(())
}

#[cfg(unix)]
fn share_dependencies(head: &Path, base: &Path) {
    let modules = head.join("node_modules");
    if modules.is_dir() && !base.join("node_modules").exists() {
        drop(std::os::unix::fs::symlink(
            &modules,
            base.join("node_modules"),
        ));
    }
}

#[cfg(not(unix))]
const fn share_dependencies(_head: &Path, _base: &Path) {}

pub(crate) fn checkout(root: &Path, sha: &str) -> Result<Tree> {
    let top = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?);
    let top = top.canonicalize().unwrap_or(top);
    let prefix = root
        .strip_prefix(&top)
        .unwrap_or_else(|_| Path::new(""))
        .to_path_buf();
    let dir = tempfile::Builder::new()
        .prefix("rasp-doctor-base-")
        .tempdir()
        .context("cannot create a folder for the base commit")?;
    let base_top = dir.path().canonicalize()?;
    extract(&top, sha, &base_top)?;
    for (old, new) in renames(&top, sha)? {
        let (from, to) = (base_top.join(&old), base_top.join(&new));
        if from.is_file() && !to.exists() {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&from, &to)?;
        }
    }
    let base_root = base_top.join(prefix);
    share_dependencies(root, &base_root);
    Ok(Tree {
        _dir: dir,
        root: base_root,
    })
}

pub(crate) fn compare(head: &mut [Finding], base: &[Finding]) -> Vec<Finding> {
    let mut left: BTreeMap<&str, usize> = BTreeMap::new();
    for finding in base {
        *left.entry(finding.fingerprint.as_str()).or_default() += 1;
    }
    let mut kept: BTreeMap<String, usize> = BTreeMap::new();
    for finding in head.iter_mut() {
        match left.get_mut(finding.fingerprint.as_str()) {
            Some(count) if *count > 0 => {
                *count -= 1;
                finding.status = "existing";
                *kept.entry(finding.fingerprint.clone()).or_default() += 1;
            }
            _ => finding.status = "new",
        }
    }
    base.iter()
        .filter(|finding| match kept.get_mut(&finding.fingerprint) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Severity;
    use crate::doctor::pack::Category;

    fn finding(fingerprint: &str) -> Finding {
        Finding {
            rule: "eslint/no-debugger".to_owned(),
            category: Category::Correctness,
            severity: Severity::Error,
            path: "a.js".to_owned(),
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 2,
            message: String::new(),
            fingerprint: fingerprint.to_owned(),
            status: "existing",
            fixable: false,
            suggestion: None,
            docs: None,
            source: None,
            pack: None,
        }
    }

    #[test]
    fn new_and_fixed_are_multisets_of_fingerprints() {
        let mut head = vec![finding("a"), finding("a"), finding("b"), finding("c")];
        let base = vec![finding("a"), finding("b"), finding("b"), finding("d")];
        let fixed = compare(&mut head, &base);
        let statuses: Vec<&str> = head.iter().map(|f| f.status).collect();
        assert_eq!(statuses, ["existing", "new", "existing", "new"]);
        let fixed: Vec<&str> = fixed.iter().map(|f| f.fingerprint.as_str()).collect();
        assert_eq!(fixed, ["b", "d"]);
    }

    #[test]
    fn short_shas_keep_seven_characters() {
        assert_eq!(short("0123456789abcdef"), "0123456");
        assert_eq!(short("abc"), "abc");
    }
}
