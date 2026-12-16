use std::{
    borrow::Cow,
    io::IsTerminal,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use bstr::{ByteSlice, ByteVec};

static MESSAGES: AtomicBool = AtomicBool::new(false);

static IGNORE_MESSAGES: AtomicBool = AtomicBool::new(false);

static ERRORED: AtomicBool = AtomicBool::new(false);

#[macro_export]
macro_rules! eprintln_locked {
    ($($tt:tt)*) => {{
        {
            use std::io::Write;

            let stdout = std::io::stdout().lock();
            let mut stderr = std::io::stderr().lock();

            if let Err(err) = write!(stderr, "rg: ") {
                if err.kind() == std::io::ErrorKind::BrokenPipe {
                    std::process::exit(0);
                } else {
                    std::process::exit(2);
                }
            }
            if let Err(err) = writeln!(stderr, $($tt)*) {
                if err.kind() == std::io::ErrorKind::BrokenPipe {
                    std::process::exit(0);
                } else {
                    std::process::exit(2);
                }
            }
            drop(stdout);
        }
    }}
}

#[macro_export]
macro_rules! message {
    ($($tt:tt)*) => {
        if $crate::messages::messages() {
            eprintln_locked!($($tt)*);
        }
    }
}

#[macro_export]
macro_rules! err_message {
    ($($tt:tt)*) => {
        $crate::messages::set_errored();
        message!($($tt)*);
    }
}

#[macro_export]
macro_rules! ignore_message {
    ($($tt:tt)*) => {
        if $crate::messages::messages() && $crate::messages::ignore_messages() {
            eprintln_locked!($($tt)*);
        }
    }
}

pub(crate) fn messages() -> bool {
    MESSAGES.load(Ordering::Relaxed)
}

pub(crate) fn set_messages(yes: bool) {
    MESSAGES.store(yes, Ordering::Relaxed)
}

pub(crate) fn ignore_messages() -> bool {
    IGNORE_MESSAGES.load(Ordering::Relaxed)
}

pub(crate) fn set_ignore_messages(yes: bool) {
    IGNORE_MESSAGES.store(yes, Ordering::Relaxed)
}

pub(crate) fn errored() -> bool {
    ERRORED.load(Ordering::Relaxed)
}

pub(crate) fn set_errored() {
    ERRORED.store(true, Ordering::Relaxed);
}

pub(crate) fn stderr_path(path: &Path) -> Cow<'_, Path> {
    if !std::io::stderr().is_terminal() {
        return Cow::Borrowed(path);
    }
    escape_path(path)
}

pub(crate) fn stderr_error(err: ignore::Error) -> ignore::Error {
    if !std::io::stderr().is_terminal() {
        return err;
    }
    escape_error(err)
}

fn escape_path(path: &Path) -> Cow<'_, Path> {
    let bytes = Vec::from_path_lossy(path);
    match grep::printer::replace_controls(&bytes) {
        Cow::Borrowed(_) => Cow::Borrowed(path),
        Cow::Owned(out) => Cow::Owned(out.to_path_lossy().into_owned()),
    }
}

fn escape_error(err: ignore::Error) -> ignore::Error {
    use ignore::Error;

    let fix = |path: PathBuf| escape_path(&path).into_owned();
    let fix_err = |err: Box<Error>| Box::new(escape_error(*err));
    match err {
        Error::Partial(errs) => Error::Partial(errs.into_iter().map(escape_error).collect()),
        Error::WithLineNumber { line, err } => Error::WithLineNumber {
            line,
            err: fix_err(err),
        },
        Error::WithPath { path, err } => Error::WithPath {
            path: fix(path),
            err: fix_err(err),
        },
        Error::WithDepth { depth, err } => Error::WithDepth {
            depth,
            err: fix_err(err),
        },
        Error::Loop { ancestor, child } => Error::Loop {
            ancestor: fix(ancestor),
            child: fix(child),
        },
        err => err,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_error_paths() {
        use ignore::Error;

        let glob = Error::Glob {
            glob: Some("{\x1b".into()),
            err: "e".into(),
        };
        let err = Error::Partial(vec![
            Error::WithPath {
                path: "a\x1b[2J".into(),
                err: Box::new(glob),
            },
            Error::Loop {
                ancestor: "b\nc".into(),
                child: "d\u{9b}".into(),
            },
        ]);
        let r = "\u{FFFD}";
        assert_eq!(
            format!(
                "a{r}[2J: error parsing glob '{{\x1b': e\n\
                 File system loop found: d{r} points to an ancestor b{r}c"
            ),
            escape_error(err).to_string()
        );
        assert!(matches!(escape_path(Path::new("a é")), Cow::Borrowed(_)));
    }
}
