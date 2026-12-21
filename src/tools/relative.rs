use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) struct Relative {
    root: PathBuf,
    base: PathBuf,
    seen: HashMap<PathBuf, String>,
}

impl Relative {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            base: dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()),
            seen: HashMap::new(),
        }
    }

    pub(crate) fn path(&mut self, file: &Path) -> String {
        if let Some(known) = self.seen.get(file) {
            return known.clone();
        }
        let shown = self.resolve(file);
        drop(self.seen.insert(file.to_path_buf(), shown.clone()));
        shown
    }

    fn resolve(&self, file: &Path) -> String {
        if !file.is_absolute() || file.starts_with(&self.root) {
            return crate::engine::relative(&self.root, file);
        }
        if let Ok(canonical) = dunce::canonicalize(file)
            && canonical.starts_with(&self.base)
        {
            return crate::engine::relative(&self.base, &canonical);
        }
        textual(&self.base, file)
            .or_else(|| textual(&self.root, file))
            .unwrap_or_else(|| slashed(file))
    }
}

fn slashed(path: &Path) -> String {
    dunce::simplified(path).to_string_lossy().replace('\\', "/")
}

fn textual(base: &Path, file: &Path) -> Option<String> {
    let prefix = format!("{}/", slashed(base).trim_end_matches('/'));
    let file = slashed(file);
    let head = file.get(..prefix.len())?;
    let same = if cfg!(windows) {
        head.eq_ignore_ascii_case(&prefix)
    } else {
        head == prefix
    };
    same.then(|| file.get(prefix.len()..).unwrap_or_default().to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Relative, textual};

    #[test]
    fn relative_and_rooted_paths_keep_their_place() {
        let mut relative = Relative::new(Path::new("/repo"));
        assert_eq!(relative.path(Path::new("src/a.swift")), "src/a.swift");
        assert_eq!(relative.path(Path::new("/repo/src/a.swift")), "src/a.swift");
    }

    #[test]
    fn a_path_through_a_symlinked_root_is_relative() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/a.swift"), "").unwrap();
        let canonical = dunce::canonicalize(dir.path()).unwrap();
        let mut relative = Relative::new(dir.path());
        assert_eq!(
            relative.path(&canonical.join("src").join("a.swift")),
            "src/a.swift"
        );
    }

    #[test]
    fn forward_slashes_match_a_root_written_with_either_separator() {
        let file = Path::new("/base/dir/Sources/App/Blank.swift");
        assert_eq!(
            textual(Path::new("/base/dir"), file).as_deref(),
            Some("Sources/App/Blank.swift")
        );
        assert_eq!(textual(Path::new("/base/other"), file), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_match_without_regard_to_case_separators_or_verbatim_prefix() {
        let file = Path::new("C:/Users/RunnerAdmin/Temp/.tmp1/Sources/App/Blank.swift");
        assert_eq!(
            textual(Path::new(r"\\?\C:\Users\runneradmin\Temp\.tmp1"), file).as_deref(),
            Some("Sources/App/Blank.swift")
        );
    }
}
