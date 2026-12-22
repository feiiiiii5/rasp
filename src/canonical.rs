use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Canonical {
    dirs: HashMap<PathBuf, PathBuf>,
}

impl Canonical {
    pub(crate) fn path(&mut self, path: &Path) -> std::io::Result<PathBuf> {
        if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
            return path.canonicalize();
        }
        self.entry(path)
    }

    pub(crate) fn entry(&mut self, path: &Path) -> std::io::Result<PathBuf> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return path.canonicalize();
        };
        if parent.as_os_str().is_empty() {
            return Ok(Path::new(".").canonicalize()?.join(name));
        }
        if let Some(dir) = self.dirs.get(parent) {
            return Ok(dir.join(name));
        }
        let dir = parent.canonicalize()?;
        let canonical = dir.join(name);
        drop(self.dirs.insert(parent.to_path_buf(), dir));
        Ok(canonical)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::Canonical;

    fn assert_matches(paths: &[PathBuf]) {
        let mut canonical = Canonical::default();
        for path in paths {
            assert_eq!(
                canonical.path(path).unwrap(),
                path.canonicalize().unwrap(),
                "{}",
                path.display()
            );
        }
    }

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/b/one.py"), "").unwrap();
        std::fs::write(dir.path().join("a/two.py"), "").unwrap();
        dir
    }

    #[test]
    fn matches_canonicalize_for_files_and_dirs() {
        let dir = tree();
        let root = dir.path();
        assert_matches(&[
            root.join("a/b/one.py"),
            root.join("a/./b/one.py"),
            root.join("a/b/../two.py"),
            root.join("a/b"),
            root.join("a/b/.."),
            root.join("a/two.py"),
        ]);
        assert_eq!(
            Canonical::default()
                .path(&root.join("a/missing.py"))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }

    #[cfg(unix)]
    #[test]
    fn matches_canonicalize_through_symlinks() {
        let dir = tree();
        let root = dir.path();
        let link = |target: &str, at: &str| {
            std::os::unix::fs::symlink(root.join(target), root.join(at)).unwrap();
        };
        link("a/b", "link");
        link("a/two.py", "a/b/alias.py");
        let paths: Vec<PathBuf> = ["link/one.py", "link", "a/b/alias.py"]
            .iter()
            .map(|path| root.join(path))
            .collect();
        assert_matches(&paths);
    }
}
