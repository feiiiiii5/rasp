use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Seek as _, SeekFrom, Write as _};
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
    let resolved = std::fs::canonicalize(path);
    if resolved
        .as_ref()
        .is_err_and(|error| error.kind() == ErrorKind::NotFound)
    {
        return std::fs::write(path, contents);
    }
    let file = OpenOptions::new().write(true).open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return (&file).write_all(contents);
    }
    if let Ok(target) = resolved
        && platform::replaceable(&file, &metadata)
        && swap(&target, &metadata, contents).is_ok()
    {
        return Ok(());
    }
    overwrite(path, &file, contents)
}

fn swap(target: &Path, metadata: &Metadata, contents: &[u8]) -> io::Result<()> {
    let directory = target.parent().ok_or(ErrorKind::InvalidInput)?;
    let staged = beside(directory, ".tmp")?;
    platform::copy_attributes(target, metadata, staged.as_file(), staged.path())?;
    staged.as_file().set_len(0)?;
    staged.as_file().write_all(contents)?;
    platform::rename(staged.into_temp_path(), target)
}

fn overwrite(path: &Path, file: &File, contents: &[u8]) -> io::Result<()> {
    let original = std::fs::read(path)?;
    let mut backup = path
        .parent()
        .ok_or_else(|| ErrorKind::InvalidInput.into())
        .and_then(|directory| beside(directory, ".backup"))
        .or_else(|_| beside(&std::env::temp_dir(), ".backup"))?;
    backup.write_all(&original)?;
    let Err(error) = fill(file, contents) else {
        return Ok(());
    };
    if fill(file, &original).is_ok() {
        return Err(error);
    }
    let kept = backup.into_temp_path().keep()?;
    Err(io::Error::new(
        error.kind(),
        format!("{error}; the original content is in {}", kept.display()),
    ))
}

fn fill(mut file: &File, contents: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.write_all(contents)?;
    let end = file.stream_position()?;
    file.set_len(end)
}

fn beside(directory: &Path, suffix: &str) -> io::Result<NamedTempFile> {
    let directory = if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    };
    tempfile::Builder::new()
        .prefix(".rasp-")
        .suffix(suffix)
        .make_in(directory, create)
}

fn create(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(unix)]
mod platform {
    use std::os::unix::fs::{MetadataExt as _, fchown};

    use super::{File, Metadata, Path, TempPath, io};

    pub(super) fn replaceable(_: &File, metadata: &Metadata) -> bool {
        metadata.nlink() == 1
    }

    pub(super) fn copy_attributes(
        target: &Path,
        metadata: &Metadata,
        staged: &File,
        staged_path: &Path,
    ) -> io::Result<()> {
        let created = staged.metadata()?;
        if (created.uid(), created.gid()) != (metadata.uid(), metadata.gid()) {
            fchown(staged, Some(metadata.uid()), Some(metadata.gid()))?;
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
}

#[cfg(windows)]
mod platform {
    use std::os::windows::fs::MetadataExt as _;

    use super::{ErrorKind, File, Metadata, Path, TempPath, io};

    const ARCHIVE: u32 = 0x20;
    const NORMAL: u32 = 0x80;
    const NOT_CONTENT_INDEXED: u32 = 0x2000;

    pub(super) fn replaceable(file: &File, metadata: &Metadata) -> bool {
        metadata.file_attributes() & !(ARCHIVE | NORMAL | NOT_CONTENT_INDEXED) == 0
            && winapi_util::file::information(file).is_ok_and(|found| found.number_of_links() == 1)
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
