use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::git;

#[derive(Debug)]
struct Kept {
    file: String,
    at: Option<PathBuf>,
    staged: Option<Vec<u8>>,
}

#[derive(Debug)]
pub(crate) struct Unstaged {
    top: PathBuf,
    dir: PathBuf,
    kept: Vec<Kept>,
}

pub(crate) fn dir(top: &Path) -> Result<PathBuf> {
    git::git_path(top, "rasp-unstaged")
}

pub(crate) fn set_aside(top: &Path, files: &[String]) -> Result<Unstaged> {
    let mut unstaged = Unstaged {
        top: top.to_owned(),
        dir: dir(top)?,
        kept: Vec::new(),
    };
    if let Err(error) = unstaged.swap(files) {
        unstaged.move_back()?;
        return Err(error);
    }
    Ok(unstaged)
}

impl Unstaged {
    fn swap(&mut self, files: &[String]) -> Result<()> {
        for file in files {
            let from = self.top.join(file);
            let at = self.dir.join(file);
            let there = from.symlink_metadata().is_ok();
            if there {
                move_file(&from, &at)?;
            }
            self.kept.push(Kept {
                file: file.clone(),
                at: there.then_some(at),
                staged: None,
            });
        }
        let mut args = vec!["checkout-index", "--force", "--"];
        args.extend(files.iter().map(String::as_str));
        drop(git::output(&self.top, &args)?);
        for kept in &mut self.kept {
            let path = self.top.join(&kept.file);
            if !path.is_symlink() {
                kept.staged = Some(read(&path)?);
            }
        }
        Ok(())
    }

    fn move_back(&self) -> Result<()> {
        for kept in &self.kept {
            let to = self.top.join(&kept.file);
            match &kept.at {
                Some(at) => move_file(at, &to)?,
                None => remove(fs::remove_file(&to), &to)?,
            }
        }
        remove(fs::remove_dir_all(&self.dir), &self.dir)
    }

    pub(crate) fn put_back(mut self) -> Result<Vec<String>> {
        let top = self.top.clone();
        self.kept
            .retain(|kept| kept.untouched(&top) || kept.join(&top).is_err());
        let apart = self
            .kept
            .iter()
            .filter(|kept| !kept.untouched(&top))
            .map(|kept| kept.file.clone())
            .collect();
        self.move_back()?;
        Ok(apart)
    }
}

impl Kept {
    fn untouched(&self, top: &Path) -> bool {
        let (Some(at), Some(staged)) = (&self.at, &self.staged) else {
            return true;
        };
        at.is_symlink() || fs::read(top.join(&self.file)).is_ok_and(|now| now == *staged)
    }

    fn join(&self, top: &Path) -> Result<()> {
        let (Some(at), Some(staged)) = (&self.at, &self.staged) else {
            return Ok(());
        };
        let now = top.join(&self.file);
        let mut base = tempfile::NamedTempFile::new()?;
        base.write_all(staged)?;
        let merged = git::merge(top, [&now, base.path(), at])?;
        crate::write::replace(&now, merged)?;
        fs::set_permissions(&now, at.metadata()?.permissions())?;
        Ok(())
    }
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

fn remove(removed: std::io::Result<()>, path: &Path) -> Result<()> {
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot delete {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn move_file(from: &Path, to: &Path) -> Result<()> {
    let moved = to
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| match fs::rename(from, to) {
            Err(error) if error.kind() == ErrorKind::CrossesDevices && !from.is_symlink() => {
                fs::copy(from, to).and_then(|_| fs::remove_file(from))
            }
            renamed => renamed,
        });
    if let Err(error) = moved {
        bail!(
            "cannot move {} to {}: {error}",
            from.display(),
            to.display()
        );
    }
    Ok(())
}
