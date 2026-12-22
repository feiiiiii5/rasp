use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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

fn run(
    args: &[String],
    stdin: Option<&str>,
    dir: &Path,
    limits: crate::child::Limits,
) -> Result<Output> {
    let rubocop = rubocop().context("RuboCop is not installed; run `gem install rubocop`")?;
    let mut command = Command::new(rubocop);
    _ = command.args(args).current_dir(dir);
    crate::child::output(&mut command, stdin, limits)
        .with_context(|| format!("cannot run {}", rubocop.display()))
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().unwrap_or(path.as_os_str());
    let args = [
        "--fix-layout".to_owned(),
        "--force-exclusion".to_owned(),
        "--stderr".to_owned(),
        "--format=quiet".to_owned(),
        "--stdin".to_owned(),
        Path::new(".").join(name).display().to_string(),
    ];
    let output = run_correction(&args, Some(text), dir, crate::child::Limits::per_file(1))?;
    if output.status.code().is_none_or(|code| code > 1) {
        bail!("{}", super::reason(&output));
    }
    Ok(undo_text_mode(String::from_utf8(output.stdout)?))
}

fn undo_text_mode(piped: String) -> String {
    if cfg!(windows) {
        piped.replace("\r\n", "\n")
    } else {
        piped
    }
}

const KEEP_LITERALS: &str = include_str!("rubocop_literals.rb");

fn run_correction(
    args: &[String],
    stdin: Option<&str>,
    dir: &Path,
    limits: crate::child::Limits,
) -> Result<Output> {
    let script = tempfile::Builder::new().suffix(".rb").tempfile()?;
    std::fs::write(script.path(), KEEP_LITERALS)?;
    let mut guarded = vec!["--require".to_owned(), script.path().display().to_string()];
    guarded.extend_from_slice(args);
    run(&guarded, stdin, dir, limits)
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

fn restore_line_endings(file: &Path, before: Option<&[u8]>) -> Result<()> {
    let crlf = |bytes: &[u8]| bytes.windows(2).any(|pair| pair == b"\r\n");
    let Some(before) = before else {
        return Ok(());
    };
    let after = std::fs::read(file)?;
    if crlf(before) || !crlf(&after) {
        return Ok(());
    }
    if let Ok(text) = String::from_utf8(after) {
        crate::write::replace(file, undo_text_mode(text))?;
    }
    Ok(())
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Result<usize> {
    if !available() {
        return Ok(0);
    }
    let before: Vec<_> = files.iter().map(|f| std::fs::read(f).ok()).collect();
    for chunk in files.chunks(256) {
        let mut args = vec![
            "--autocorrect".to_owned(),
            "--force-exclusion".to_owned(),
            "--format=quiet".to_owned(),
        ];
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run_correction(
            &args,
            None,
            root,
            crate::child::Limits::per_file(chunk.len()),
        )?;
        if output.status.code().is_none_or(|code| code > 1) {
            bail!("rubocop --autocorrect failed: {}", super::reason(&output));
        }
    }
    if cfg!(windows) {
        for (file, old) in files.iter().zip(&before) {
            restore_line_endings(file, old.as_deref())?;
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
        let output = run(
            &args,
            None,
            root,
            crate::child::Limits::per_file(chunk.len()),
        )?;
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
