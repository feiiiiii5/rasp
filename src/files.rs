use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::{Args, ValueEnum};
use regex::Regex;

use crate::engine::{self, WalkEntry, relative};
use crate::grep::{glob_matches, globset, starts};
use crate::style::{self, Style, plural};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Kind {
    #[value(name = "f")]
    File,
    #[value(name = "d")]
    Dir,
}

#[derive(Debug, Args, Clone)]
pub(crate) struct FilesArgs {
    #[arg(help = "Regular expression matched against each file name")]
    pattern: Option<String>,
    #[arg(help = "Directories to search, defaults to the current directory")]
    paths: Vec<PathBuf>,
    #[arg(
        short = 'g',
        long = "glob",
        value_name = "GLOB",
        help = "Match names or paths with a glob instead of a regex"
    )]
    globs: Vec<String>,
    #[arg(
        short = 't',
        long = "type",
        value_enum,
        help = "Only list files (f) or directories (d)"
    )]
    kind: Option<Kind>,
    #[arg(short = 'H', long, help = "Include hidden files and directories")]
    hidden: bool,
    #[arg(long, help = "Print the results as JSON")]
    json: bool,
}

pub(crate) struct Filter {
    regex: Option<Regex>,
    globs: Option<globset::GlobSet>,
    kind: Option<Kind>,
}

impl Filter {
    pub(crate) fn new(pattern: Option<&str>, globs: &[String], kind: Option<Kind>) -> Result<Self> {
        let regex = pattern
            .map(|p| Regex::new(p).with_context(|| format!("invalid pattern `{p}`")))
            .transpose()?;
        Ok(Self {
            regex,
            globs: globset(globs)?,
            kind,
        })
    }

    pub(crate) fn accepts(&self, entry: &WalkEntry, rel: &str) -> bool {
        let kind_ok = match self.kind {
            Some(Kind::File) => !entry.is_dir,
            Some(Kind::Dir) => entry.is_dir,
            None => true,
        };
        let name = rel.rsplit('/').next().unwrap_or(rel);
        kind_ok
            && self.regex.as_ref().is_none_or(|re| re.is_match(name))
            && self.globs.as_ref().is_none_or(|set| glob_matches(set, rel))
    }
}

impl std::fmt::Debug for Filter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Filter")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

pub(crate) fn run(args: &FilesArgs) -> Result<ExitCode> {
    let started = Instant::now();
    let cwd = std::env::current_dir()?;
    let filter = Filter::new(args.pattern.as_deref(), &args.globs, args.kind)?;
    let entries = engine::walk(&starts(&cwd, &args.paths), args.hidden);
    let scanned = entries.len();
    let mut found: Vec<String> = entries
        .iter()
        .filter_map(|e| {
            let rel = relative(&cwd, &e.path);
            filter.accepts(e, &rel).then_some(rel)
        })
        .collect();
    found.sort_unstable();
    let mut out = std::io::stdout().lock();
    if args.json {
        serde_json::to_writer(&mut out, &found)?;
        writeln!(out)?;
    } else {
        let style = Style::stdout();
        for path in &found {
            let (dir, name) = path
                .rsplit_once('/')
                .map_or(("", path.as_str()), |(d, n)| (d, n));
            if dir.is_empty() {
                writeln!(out, "{}", style.bold(name))?;
            } else {
                writeln!(out, "{}/{}", style.cyan(dir), style.bold(name))?;
            }
        }
        let mut err = std::io::stderr().lock();
        let err_style = Style::detect(std::io::IsTerminal::is_terminal(&std::io::stderr()));
        writeln!(
            err,
            "{}",
            style::timing(
                err_style,
                &format!(
                    "Matched {} of {}",
                    plural(found.len(), "path"),
                    plural(scanned, "path")
                ),
                started.elapsed()
            )
        )?;
    }
    Ok(if found.is_empty() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Filter, Kind};
    use crate::engine::WalkEntry;

    fn entry(is_dir: bool) -> WalkEntry {
        WalkEntry {
            path: PathBuf::new(),
            is_dir,
        }
    }

    #[test]
    fn filters_by_name_glob_and_kind() {
        let re = Filter::new(Some("^ma.*\\.rs$"), &[], Some(Kind::File)).unwrap();
        assert!(re.accepts(&entry(false), "src/main.rs"), "regex on name");
        assert!(
            !re.accepts(&entry(false), "main/lib.rs"),
            "dir part ignored"
        );
        assert!(!re.accepts(&entry(true), "src/main.rs"), "kind filter");
        let glob = Filter::new(None, &["*.toml".to_owned()], None).unwrap();
        assert!(glob.accepts(&entry(false), "a/Cargo.toml"), "glob on name");
        assert!(!glob.accepts(&entry(false), "a/Cargo.lock"), "glob miss");
    }
}
