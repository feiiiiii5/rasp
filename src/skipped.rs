use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

const MIB: u64 = 1024 * 1024;
const MAX_MIB: u64 = 10;
pub(crate) const MAX_BYTES: u64 = MAX_MIB * MIB;

static REPORTED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

pub(crate) fn report(path: &Path, reason: &dyn std::fmt::Display) {
    let first = REPORTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(path.to_path_buf());
    if first {
        drop(writeln!(
            std::io::stderr().lock(),
            "warning: skipped {}: {reason}",
            shown(path)
        ));
    }
}

pub(crate) fn walk_error(error: &ignore::Error) {
    match error {
        ignore::Error::WithPath { path, err } => report(path, &reason(err)),
        ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => {
            walk_error(err);
        }
        ignore::Error::Partial(errors) => errors.iter().for_each(walk_error),
        ignore::Error::Loop { child, .. } => report(child, &"it is a symlink loop"),
        other => drop(writeln!(std::io::stderr().lock(), "warning: {other}")),
    }
}

pub(crate) fn read_error(path: &Path, error: &std::io::Error) {
    if error.kind() != std::io::ErrorKind::NotFound {
        report(path, error);
    }
}

pub(crate) fn too_large(path: &Path, len: u64) -> bool {
    let large = len > MAX_BYTES;
    if large {
        report(
            path,
            &format!("{} MiB is over the {MAX_MIB} MiB limit", len.div_ceil(MIB)),
        );
    }
    large
}

fn reason(error: &ignore::Error) -> String {
    match error {
        ignore::Error::Io(error) => error.to_string(),
        ignore::Error::WithDepth { err, .. }
        | ignore::Error::WithLineNumber { err, .. }
        | ignore::Error::WithPath { err, .. } => reason(err),
        other => other.to_string(),
    }
}

pub(crate) fn shown(path: &Path) -> String {
    let relative = std::env::current_dir().ok().and_then(|cwd| {
        let canonical = cwd.canonicalize().ok();
        [Some(cwd), canonical]
            .into_iter()
            .flatten()
            .find_map(|base| path.strip_prefix(base).ok().map(Path::to_path_buf))
    });
    let shown = relative
        .as_deref()
        .unwrap_or_else(|| dunce::simplified(path));
    let text = crate::slash::path(shown);
    if text.is_empty() {
        ".".to_owned()
    } else {
        text.trim_start_matches("./").to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_error_names_the_innermost_reason() {
        let error = ignore::Error::WithDepth {
            depth: 1,
            err: Box::new(ignore::Error::Io(std::io::Error::from(
                std::io::ErrorKind::PermissionDenied,
            ))),
        };
        assert_eq!(reason(&error), "permission denied");
    }

    #[test]
    fn sizes_over_the_limit_are_reported_in_mebibytes() {
        assert!(!too_large(Path::new("small.js"), MAX_BYTES));
        assert!(too_large(Path::new("big.js"), MAX_BYTES + 1));
    }
}
