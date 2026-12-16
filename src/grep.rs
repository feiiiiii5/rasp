use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};

pub(crate) fn globset(globs: &[String]) -> Result<Option<GlobSet>> {
    if globs.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for glob in globs {
        _ = builder.add(Glob::new(glob).with_context(|| format!("invalid glob `{glob}`"))?);
    }
    Ok(Some(builder.build()?))
}

pub(crate) fn glob_matches(set: &GlobSet, rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    set.is_match(rel) || set.is_match(name)
}

pub(crate) fn starts(cwd: &Path, paths: &[PathBuf]) -> Vec<PathBuf> {
    if paths.is_empty() {
        vec![cwd.to_path_buf()]
    } else {
        paths.iter().map(|p| cwd.join(p)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{glob_matches, globset};

    #[test]
    fn globs_match_name_or_path() {
        let set = globset(&["*.rs".to_owned()]).unwrap().unwrap();
        assert!(glob_matches(&set, "src/main.rs"), "name match");
        assert!(!glob_matches(&set, "src/main.ts"), "no match");
    }
}
