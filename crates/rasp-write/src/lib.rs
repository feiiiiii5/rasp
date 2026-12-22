use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;
use std::sync::{PoisonError, RwLock, RwLockWriteGuard};

use tempfile::{NamedTempFile, TempPath};

static WRITING: RwLock<()> = RwLock::new(());

pub fn wait_and_block() -> RwLockWriteGuard<'static, ()> {
    WRITING.write().unwrap_or_else(PoisonError::into_inner)
}

pub fn replace(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let _writing = WRITING.read().unwrap_or_else(PoisonError::into_inner);
    let contents = contents.as_ref();
    let target = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(error) if error.kind() == ErrorKind::NotFound => return create(path, contents),
        Err(error) if std::fs::symlink_metadata(path)?.is_symlink() => return Err(error),
        Err(_) => path.to_path_buf(),
    };
    let file = OpenOptions::new().write(true).open(&target)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return (&file).write_all(contents);
    }
    if platform::links(&file, &metadata)? > 1 {
        return Err(io::Error::other(
            "it has more than one hard link, so it cannot be replaced in one step",
        ));
    }
    drop(file);
    swap(&target, &metadata, contents).map_err(|error| {
        if error.kind() == ErrorKind::PermissionDenied {
            io::Error::new(
                error.kind(),
                format!("it cannot be replaced in one step: {error}"),
            )
        } else {
            error
        }
    })
}

fn create(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut path = path.to_path_buf();
    while let Ok(target) = std::fs::read_link(&path) {
        path = parent(&path).join(target);
    }
    let mut staged = beside(parent(&path), |options| permit(options, 0o666))?;
    staged.write_all(contents)?;
    settle(staged.as_file())?;
    staged.persist(&path).map(drop).map_err(|error| error.error)
}

fn swap(target: &Path, metadata: &Metadata, contents: &[u8]) -> io::Result<()> {
    let staged = beside(parent(target), |options| {
        platform::carry_attributes(options, metadata);
    })?;
    platform::copy_attributes(target, metadata, staged.as_file(), staged.path())?;
    staged.as_file().set_len(0)?;
    staged.as_file().write_all(contents)?;
    settle(staged.as_file())?;
    platform::rename(staged.into_temp_path(), target)
}

fn settle(file: &File) -> io::Result<()> {
    match platform::sync(file) {
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::InvalidInput | ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        synced => synced,
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn beside(directory: &Path, prepare: impl Fn(&mut OpenOptions)) -> io::Result<NamedTempFile> {
    tempfile::Builder::new()
        .prefix(".rasp-")
        .suffix(".tmp")
        .make_in(directory, |path| {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            prepare(&mut options);
            options.open(path)
        })
}

#[cfg(unix)]
fn permit(options: &mut OpenOptions, mode: u32) {
    std::os::unix::fs::OpenOptionsExt::mode(options, mode);
}

#[cfg(not(unix))]
const fn permit(_: &mut OpenOptions, _: u32) {}

#[cfg(unix)]
mod platform {
    use std::os::unix::fs::{MetadataExt as _, fchown};

    use super::{File, Metadata, OpenOptions, Path, TempPath, io, permit};

    pub(super) fn links(_: &File, metadata: &Metadata) -> io::Result<u64> {
        Ok(metadata.nlink())
    }

    pub(super) fn carry_attributes(options: &mut OpenOptions, _: &Metadata) {
        permit(options, 0o600);
    }

    #[cfg(not(target_vendor = "apple"))]
    pub(super) fn sync(file: &File) -> io::Result<()> {
        file.sync_data()
    }

    #[cfg(target_vendor = "apple")]
    pub(super) fn sync(file: &File) -> io::Result<()> {
        use nix::fcntl::{FcntlArg, fcntl};
        fcntl(file, FcntlArg::F_BARRIERFSYNC)
            .map(drop)
            .or_else(|_| file.sync_data())
    }

    const fn group_has_no_say(mode: u32) -> bool {
        const SET_GROUP: u32 = 0o2000;
        (mode >> 3) & 0o7 == mode & 0o7 && mode & SET_GROUP == 0
    }

    pub(super) fn copy_attributes(
        target: &Path,
        metadata: &Metadata,
        staged: &File,
        staged_path: &Path,
    ) -> io::Result<()> {
        let created = staged.metadata()?;
        if (created.uid(), created.gid()) != (metadata.uid(), metadata.gid()) {
            fchown(staged, Some(metadata.uid()), Some(metadata.gid())).or_else(|error| {
                let own = created.uid() == metadata.uid();
                if own && group_has_no_say(metadata.mode()) {
                    Ok(())
                } else {
                    Err(error)
                }
            })?;
        }
        copy_extended(target, staged_path)?;
        staged.set_permissions(metadata.permissions())
    }

    #[cfg(target_os = "linux")]
    fn copy_extended(target: &Path, staged: &Path) -> io::Result<()> {
        let wanted: Vec<_> = match xattr::list(target) {
            Ok(names) => names.collect(),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => return Ok(()),
            Err(error) => return Err(error),
        };
        for name in xattr::list(staged)?.filter(|name| !wanted.contains(name)) {
            xattr::remove(staged, name)?;
        }
        for name in wanted {
            let value = xattr::get(target, &name)?.unwrap_or_default();
            if xattr::get(staged, &name)?.as_ref() != Some(&value) {
                xattr::set(staged, &name, &value)?;
            }
        }
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    fn copy_extended(target: &Path, staged: &Path) -> io::Result<()> {
        std::fs::copy(target, staged).map(drop)
    }

    pub(super) fn rename(staged: TempPath, target: &Path) -> io::Result<()> {
        staged.persist(target).map_err(|error| error.error)
    }

    #[cfg(test)]
    mod tests {
        use super::group_has_no_say;

        #[test]
        fn only_a_group_with_the_rights_of_everyone_can_change() {
            for mode in [0o644, 0o755, 0o600, 0o100_644] {
                assert!(group_has_no_say(mode), "{mode:o}");
            }
            for mode in [0o640, 0o664, 0o604, 0o750, 0o2755] {
                assert!(!group_has_no_say(mode), "{mode:o}");
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};

    use super::{ErrorKind, File, Metadata, OpenOptions, Path, TempPath, io};

    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    const ARCHIVE: u32 = 0x20;
    const NOT_CONTENT_INDEXED: u32 = 0x2000;

    pub(super) fn links(file: &File, _: &Metadata) -> io::Result<u64> {
        winapi_util::file::information(file).map(|found| found.number_of_links())
    }

    pub(super) fn carry_attributes(options: &mut OpenOptions, metadata: &Metadata) {
        options.attributes(
            metadata.file_attributes() & (HIDDEN | SYSTEM | ARCHIVE | NOT_CONTENT_INDEXED),
        );
    }

    pub(super) fn sync(file: &File) -> io::Result<()> {
        file.sync_data()
    }

    pub(super) fn copy_attributes(_: &Path, _: &Metadata, _: &File, _: &Path) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn rename(staged: TempPath, target: &Path) -> io::Result<()> {
        let (Some(from), Some(to)) = (staged.to_str(), target.to_str()) else {
            return Err(ErrorKind::InvalidInput.into());
        };
        let replaced = winsafe::ReplaceFile(to, from, None, winsafe::co::REPLACEFILE::default());
        if replaced.is_ok() {
            return Ok(());
        }
        if target.try_exists().unwrap_or(false) {
            return Err(io::Error::other("the file could not be replaced"));
        }
        staged.persist(target).map_err(|mut failed| {
            failed.path.disable_cleanup(true);
            failed.error
        })
    }
}
