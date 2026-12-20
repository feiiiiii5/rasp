use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::Found;
use super::tool_key::Key;
use crate::diagnostic::Severity;

pub(crate) fn is_ruby(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext, "rb" | "rake" | "gemspec" | "ru"))
        || matches!(name, "Gemfile" | "Rakefile")
}

fn rubocop() -> Option<&'static PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            if let Some(path) = std::env::var_os("RASP_RUBOCOP") {
                return Some(PathBuf::from(path));
            }
            let names: &[&str] = if cfg!(windows) {
                &["rubocop.bat", "rubocop.cmd", "rubocop.exe"]
            } else {
                &["rubocop"]
            };
            std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| {
                names
                    .iter()
                    .map(|name| dir.join(name))
                    .find(|path| path.is_file())
            })
        })
        .as_ref()
}

pub(crate) fn format_identity(key: &mut Key, root: &Path) -> Option<()> {
    let rubocop = rubocop()?;
    key.binary(rubocop)?;
    key.probe(rubocop, &["--version"], root)
}

pub(crate) fn available() -> bool {
    rubocop().is_some()
}

fn run(args: &[String], stdin: Option<&str>, dir: &Path) -> Result<Output> {
    let rubocop = rubocop().context("RuboCop is not installed; run `gem install rubocop`")?;
    let mut child = Command::new(rubocop)
        .args(args)
        .current_dir(dir)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {}", rubocop.display()))?;
    let writer = stdin.zip(child.stdin.take()).map(|(text, mut pipe)| {
        let text = text.to_owned();
        std::thread::spawn(move || pipe.write_all(text.as_bytes()))
    });
    let output = child.wait_with_output()?;
    if let Some(writer) = writer {
        drop(writer.join());
    }
    Ok(output)
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let args = [
        "--fix-layout".to_owned(),
        "--stderr".to_owned(),
        "--format=quiet".to_owned(),
        "--stdin".to_owned(),
        path.display().to_string(),
    ];
    let output = run(&args, Some(text), dir)?;
    if output.status.code().is_none_or(|code| code > 1) {
        bail!("{}", super::reason(&output));
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[derive(Deserialize)]
struct Report {
    files: Vec<FileReport>,
}

#[derive(Deserialize)]
struct FileReport {
    path: String,
    offenses: Vec<Offense>,
}

#[derive(Deserialize)]
struct Offense {
    severity: String,
    message: String,
    cop_name: String,
    location: Location,
}

#[derive(Deserialize)]
struct Location {
    start_line: usize,
    start_column: usize,
    last_line: usize,
    last_column: usize,
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Result<usize> {
    if !available() {
        return Ok(0);
    }
    let before: Vec<_> = files.iter().map(|f| std::fs::read(f).ok()).collect();
    for chunk in files.chunks(256) {
        let mut args = vec!["--autocorrect".to_owned(), "--format=quiet".to_owned()];
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run(&args, None, root)?;
        if output.status.code().is_none_or(|code| code > 1) {
            bail!("rubocop --autocorrect failed: {}", super::reason(&output));
        }
    }
    Ok(files
        .iter()
        .zip(before)
        .filter(|(file, old)| std::fs::read(file).ok() != *old)
        .count())
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    if !available() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let mut args = vec!["--format=json".to_owned(), "--force-exclusion".to_owned()];
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run(&args, None, root)?;
        let Ok(report) = serde_json::from_slice::<Report>(&output.stdout) else {
            bail!("rubocop failed: {}", super::reason(&output));
        };
        for file in report.files {
            let path = crate::engine::relative(root, &root.join(&file.path));
            for offense in file.offenses {
                found.push(Found {
                    rule: format!("rubocop/{}", offense.cop_name),
                    severity: if matches!(offense.severity.as_str(), "fatal" | "error" | "warning")
                    {
                        Severity::Error
                    } else {
                        Severity::Warn
                    },
                    path: path.clone(),
                    line: offense.location.start_line,
                    column: offense.location.start_column,
                    end_line: offense.location.last_line,
                    end_column: offense.location.last_column,
                    message: offense.message,
                    fixes: Vec::new(),
                });
            }
        }
    }
    Ok(found)
}
