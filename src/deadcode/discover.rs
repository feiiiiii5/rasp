use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::Lang;

pub(crate) const LOOKED_FOR: &str = "package.json, pyproject.toml, setup.py, setup.cfg, requirements*.txt, Cargo.toml or Python file";

fn is_manifest(lang: Lang, name: &str) -> bool {
    match lang {
        Lang::Js => name == "package.json",
        Lang::Python => {
            matches!(name, "pyproject.toml" | "setup.py" | "setup.cfg")
                || (name.starts_with("requirements")
                    && Path::new(name)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("txt")))
        }
        Lang::Rust => name == "Cargo.toml",
    }
}

pub(crate) fn has_manifest(dir: &Path, lang: Lang) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_type().is_ok_and(|kind| !kind.is_dir())
                && is_manifest(lang, &entry.file_name().to_string_lossy())
        })
    })
}

#[derive(Debug, Default)]
pub(crate) struct Nested {
    pub(crate) roots: BTreeMap<Lang, Vec<PathBuf>>,
    pub(crate) python_files: Vec<PathBuf>,
}

pub(crate) fn nested(base: &Path, langs: &[Lang]) -> Nested {
    let start = base.to_path_buf();
    let walker = ignore::WalkBuilder::new(base)
        .add_custom_ignore_filename(".raspignore")
        .git_global(false)
        .require_git(false)
        .filter_entry(move |entry| {
            entry.depth() == 0
                || !(entry.file_type().is_some_and(|kind| kind.is_dir())
                    && crate::engine::is_excluded_dir(&start, entry.path()))
        })
        .build();
    let mut found: BTreeMap<Lang, Vec<PathBuf>> = BTreeMap::new();
    let mut python_files = Vec::new();
    for entry in walker {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                crate::skipped::walk_error(&error);
                continue;
            }
        };
        if entry.depth() == 0 || entry.file_type().is_none_or(|kind| kind.is_dir()) {
            continue;
        }
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "py") {
            python_files.push(path.to_path_buf());
        }
        let (Some(name), Some(dir)) = (path.file_name(), path.parent()) else {
            continue;
        };
        let name = name.to_string_lossy();
        for &lang in langs {
            if dir != base && is_manifest(lang, &name) {
                found.entry(lang).or_default().push(dir.to_path_buf());
            }
        }
    }
    python_files.sort();
    let roots = found
        .into_iter()
        .map(|(lang, dirs)| (lang, shallowest(dirs)))
        .collect();
    Nested {
        roots,
        python_files,
    }
}

fn shallowest(mut dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    dirs.sort_by(|a, b| {
        a.components()
            .count()
            .cmp(&b.components().count())
            .then_with(|| a.cmp(b))
    });
    dirs.dedup();
    let mut kept: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if !kept.iter().any(|root| dir.starts_with(root)) {
            kept.push(dir);
        }
    }
    kept.sort();
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(root: &Path, rel: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }

    #[test]
    fn finds_the_shallowest_project_per_language_and_skips_ignored_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        for rel in [
            "web/package.json",
            "web/packages/ui/package.json",
            "web/node_modules/left-pad/package.json",
            "api/pyproject.toml",
            "api/.venv/lib/site/setup.py",
            "scripts/requirements-dev.txt",
            "tools/cli/Cargo.toml",
            "tools/cli/vendor/dep/Cargo.toml",
            "skipped/package.json",
            "api/app.py",
        ] {
            touch(&root, rel);
        }
        std::fs::write(root.join(".raspignore"), "skipped/\n").unwrap();
        let found = nested(&root, &[Lang::Js, Lang::Python, Lang::Rust]);
        let rel = |lang: Lang| -> Vec<String> {
            found.roots.get(&lang).map_or_default(|dirs| {
                dirs.iter()
                    .map(|dir| crate::engine::relative(&root, dir))
                    .collect()
            })
        };
        assert_eq!(rel(Lang::Js), ["web"]);
        assert_eq!(rel(Lang::Python), ["api", "scripts"]);
        assert_eq!(rel(Lang::Rust), ["tools/cli"]);
        assert_eq!(found.python_files, [root.join("api/app.py")]);
    }

    #[test]
    fn a_manifest_at_the_base_is_not_a_nested_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        touch(&root, "requirements-dev.txt");
        assert!(has_manifest(&root, Lang::Python));
        assert!(!has_manifest(&root, Lang::Js));
        assert!(nested(&root, &[Lang::Python]).roots.is_empty());
    }
}
