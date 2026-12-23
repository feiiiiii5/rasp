use std::fs::{File, Metadata};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RACY_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) size: u64,
    pub(super) modified: i64,
    pub(super) changed: i64,
    pub(super) file: u128,
}

impl Stamp {
    pub(super) const UNKNOWN: Self = Self {
        size: u64::MAX,
        modified: i64::MIN,
        changed: i64::MIN,
        file: u128::MAX,
    };

    fn settled(self) -> Self {
        let latest = self.modified.max(self.changed);
        let window = i64::try_from(RACY_WINDOW.as_nanos()).unwrap_or(i64::MAX);
        if nanos(SystemTime::now()).saturating_sub(latest) < window || latest == i64::MAX {
            return Self::UNKNOWN;
        }
        self
    }

    pub(super) fn known(self) -> bool {
        self != Self::UNKNOWN
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FileState {
    pub(crate) len: u64,
    pub(super) stamp: Stamp,
}

impl FileState {
    pub(crate) fn of(path: &Path, meta: &Metadata) -> Self {
        Self {
            len: meta.len(),
            stamp: stamp(path, meta).map_or(Stamp::UNKNOWN, Stamp::settled),
        }
    }
}

pub(super) fn nanos(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or_else(
        |before| i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |nanos| -nanos),
        |after| i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
    )
}

#[cfg(unix)]
fn joined(seconds: i64, nanos: i64) -> Option<i64> {
    seconds.checked_mul(1_000_000_000)?.checked_add(nanos)
}

#[cfg(unix)]
fn stamp(_path: &Path, meta: &Metadata) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt as _;
    Some(Stamp {
        size: meta.len(),
        modified: joined(meta.mtime(), meta.mtime_nsec())?,
        changed: joined(meta.ctime(), meta.ctime_nsec())?,
        file: (u128::from(meta.dev()) << 64) | u128::from(meta.ino()),
    })
}

#[cfg(windows)]
fn stamp(path: &Path, meta: &Metadata) -> Option<Stamp> {
    use std::os::windows::fs::MetadataExt as _;
    let handle = winapi_util::Handle::from_path_any(path).ok()?;
    let info = winapi_util::file::information(&handle).ok()?;
    Some(Stamp {
        size: meta.len(),
        modified: nanos(meta.modified().ok()?),
        changed: i64::try_from(meta.creation_time()).ok()?,
        file: (u128::from(info.volume_serial_number()) << 64) | u128::from(info.file_index()),
    })
}

#[cfg(not(any(unix, windows)))]
fn stamp(_path: &Path, _meta: &Metadata) -> Option<Stamp> {
    None
}

const WORTH_OPENING: usize = 3;

pub(crate) fn states(files: &[impl AsRef<Path>]) -> Vec<std::io::Result<FileState>> {
    let folder = files
        .first()
        .filter(|_| cfg!(unix) && files.len() >= WORTH_OPENING)
        .and_then(|file| File::open(file.as_ref().parent()?).ok());
    files
        .iter()
        .map(AsRef::as_ref)
        .map(|path| {
            folder
                .as_ref()
                .and_then(|folder| seen_from_inside(folder, path))
                .map_or_else(
                    || std::fs::metadata(path).map(|meta| FileState::of(path, &meta)),
                    Ok,
                )
        })
        .collect()
}

#[cfg(unix)]
fn seen_from_inside(folder: &File, path: &Path) -> Option<FileState> {
    use nix::sys::stat::fstatat;
    let stat = fstatat(folder, path.file_name()?, nix::fcntl::AtFlags::empty()).ok()?;
    let long = |value: i128| i64::try_from(value).ok();
    let dev = u128::from_ne_bytes(i128::from(stat.st_dev).to_ne_bytes()) & u128::from(u64::MAX);
    let len = u64::try_from(stat.st_size).ok()?;
    let whole = |seconds: i128, nanos: i128| joined(long(seconds)?, long(nanos)?);
    let stamp = whole(i128::from(stat.st_mtime), i128::from(stat.st_mtime_nsec))
        .zip(whole(
            i128::from(stat.st_ctime),
            i128::from(stat.st_ctime_nsec),
        ))
        .map_or(Stamp::UNKNOWN, |(modified, changed)| {
            Stamp {
                size: len,
                modified,
                changed,
                file: (dev << 64) | u128::from(stat.st_ino),
            }
            .settled()
        });
    Some(FileState { len, stamp })
}

#[cfg(not(unix))]
const fn seen_from_inside(_folder: &File, _path: &Path) -> Option<FileState> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_looks_the_same_from_inside_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let old = SystemTime::now() - Duration::from_hours(1);
        let files: Vec<_> = ["a", "b c", "\u{e4}"]
            .iter()
            .map(|name| dir.path().join(name))
            .collect();
        for (number, file) in files.iter().enumerate() {
            std::fs::write(file, "x".repeat(number)).unwrap();
            File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        std::thread::sleep(RACY_WINDOW + Duration::from_millis(100));
        for (file, inside) in files.iter().zip(states(&files)) {
            let inside = inside.unwrap();
            let outside = FileState::of(file, &std::fs::metadata(file).unwrap());
            assert_eq!((inside.len, inside.stamp), (outside.len, outside.stamp));
            assert!(inside.stamp.known());
        }
        let gone = states(&["x", "y", "z"].map(|name| dir.path().join(name)));
        assert!(
            gone.iter()
                .all(|state| state.as_ref().unwrap_err().kind() == std::io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn a_file_that_just_changed_has_no_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new");
        std::fs::write(&file, "x").unwrap();
        let state = states(&[&file]).remove(0).unwrap();
        assert_eq!(state.len, 1);
        assert!(!state.stamp.known());
    }
}
