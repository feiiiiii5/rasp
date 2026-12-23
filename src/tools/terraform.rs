use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use rayon::prelude::*;
use serde::Deserialize;

use super::lint_cache::Linted;
use super::managed::{Archive, Asset, Tool};
use super::{FileFailure, Found, run_tool};
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TerraformLint {
    config: Option<String>,
}
use crate::diagnostic::Severity;

pub(crate) static TERRAFORM: Tool = Tool {
    name: "terraform",
    version: "1.17.3",
    env: "RASP_TERRAFORM",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_linux_amd64.zip",
            sha256: "c020da3e2b9e6ab1484119034bfe4233aa2b1669fc10e2455edded020ccd0510",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_linux_arm64.zip",
            sha256: "f776c79bfd8ab9c2ddef36a2a2c27b8b44f9cd0ab56f7e6ce1e39e5884a985db",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_darwin_amd64.zip",
            sha256: "f5dc415ff9368b0856f3c97c90191bf4715f9f9cfcbd6e9c9926515cd1f9f2c4",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_darwin_arm64.zip",
            sha256: "1ec818694f4905a016f34daf131ea6e8a058d1c8fb031eca3b63a19d1f22d184",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_windows_amd64.zip",
            sha256: "21755094fca331f6e29c07f8cb43fbf2827416ed35798eea32fcf6dade10b1b9",
            archive: Archive::Zip,
            member: "terraform.exe",
        },
    ],
};

pub(crate) static TFLINT: Tool = Tool {
    name: "tflint",
    version: "0.66.0",
    env: "RASP_TFLINT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/terraform-linters/tflint/releases/download/v0.66.0/tflint_linux_amd64.zip",
            sha256: "22be11cadc25cd02401e94c0ccc91aa63467debb8485c2a755d98f4c0a9d1e2e",
            archive: Archive::Zip,
            member: "tflint",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/terraform-linters/tflint/releases/download/v0.66.0/tflint_linux_arm64.zip",
            sha256: "1105a0a5ddee7cdac7957a3475571a946b839192ea1bc0c722c6c4686001067e",
            archive: Archive::Zip,
            member: "tflint",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/terraform-linters/tflint/releases/download/v0.66.0/tflint_darwin_amd64.zip",
            sha256: "e2d98b60adb2602a252ee9efb036e237edf13c8fda91f4d513d3357e1a01a889",
            archive: Archive::Zip,
            member: "tflint",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/terraform-linters/tflint/releases/download/v0.66.0/tflint_darwin_arm64.zip",
            sha256: "859b26af07ead7e65cee7eec9d050b2e2571dc28395b7a39191cae088cd67803",
            archive: Archive::Zip,
            member: "tflint",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/terraform-linters/tflint/releases/download/v0.66.0/tflint_windows_amd64.zip",
            sha256: "e3acd1d89c735ce6e09108c9277f26076ebeb385c1f77a73c1cbf1826ed626a7",
            archive: Archive::Zip,
            member: "tflint.exe",
        },
    ],
};

pub(crate) fn is_terraform(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext, "tf" | "tfvars"))
        || [".tftest.hcl", ".tfmock.hcl", ".tfquery.hcl"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let args = ["fmt".to_owned(), "-no-color".to_owned(), "-".to_owned()];
    let output = run_tool(
        &TERRAFORM,
        &args,
        Some(text),
        path.parent(),
        crate::child::Limits::per_file(1),
    )?;
    if !output.status.success() {
        let message = super::message::message(&String::from_utf8_lossy(&output.stderr))
            .replace("<stdin>", &path.display().to_string());
        bail!("{message}");
    }
    Ok(with_end_of(text, String::from_utf8(output.stdout)?))
}

fn with_end_of(text: &str, mut formatted: String) -> String {
    if !text.ends_with('\n') && formatted.ends_with('\n') {
        _ = formatted.pop();
    }
    formatted
}

const BATCH: usize = 256;

pub(crate) fn format_all(files: &[(&Path, &str)]) -> Vec<Result<String>> {
    files.par_chunks(BATCH).flat_map(format_batch).collect()
}

fn format_batch(files: &[(&Path, &str)]) -> Vec<Result<String>> {
    let mut formatted = format_together(files).unwrap_or_default();
    formatted.resize(files.len(), None);
    files
        .par_iter()
        .zip(formatted)
        .map(|((path, text), formatted)| formatted.map_or_else(|| format(path, text), Ok))
        .collect()
}

fn format_together(files: &[(&Path, &str)]) -> Result<Vec<Option<String>>> {
    if files.len() == 1 {
        return Ok(Vec::new());
    }
    let dir = tempfile::tempdir()?;
    let target = |index: usize| dir.path().join(format!("{index}.tf"));
    for (index, (_, text)) in files.iter().enumerate() {
        std::fs::write(target(index), text)?;
    }
    let output = run_tool(
        &TERRAFORM,
        &["fmt", "-no-color", "-list=false", "."].map(str::to_owned),
        None,
        Some(dir.path()),
        crate::child::Limits::per_batch(files.len()),
    )?;
    let reason = String::from_utf8_lossy(&output.stderr);
    let broken: Vec<usize> = reason.lines().filter_map(broken_file).collect();
    let errors = reason
        .lines()
        .filter(|line| line.starts_with("Error: "))
        .count();
    if !output.status.success() && (errors == 0 || broken.len() < errors) {
        bail!("{reason}");
    }
    files
        .iter()
        .enumerate()
        .map(|(index, (_, text))| {
            if broken.contains(&index) {
                return Ok(None);
            }
            let formatted = std::fs::read_to_string(target(index))?;
            Ok(Some(with_end_of(text, formatted)))
        })
        .collect()
}

fn broken_file(line: &str) -> Option<usize> {
    let (name, _) = line
        .trim_start()
        .strip_prefix("on ")?
        .split_once(".tf line ")?;
    name.parse().ok()
}

#[derive(Deserialize)]
struct Report {
    #[serde(default)]
    issues: Vec<Issue>,
    #[serde(default)]
    errors: Vec<Problem>,
}

#[derive(Deserialize)]
struct Issue {
    rule: Rule,
    message: String,
    range: Range,
}

#[derive(Deserialize)]
struct Rule {
    name: String,
    severity: String,
}

#[derive(Deserialize)]
struct Problem {
    #[serde(default)]
    summary: Option<String>,
    message: String,
    range: Option<Range>,
}

impl Problem {
    fn place(&self) -> Option<&Range> {
        self.range
            .as_ref()
            .filter(|range| !range.filename.is_empty())
    }

    fn text(&self) -> String {
        match &self.summary {
            Some(summary) if !summary.is_empty() => format!("{summary}: {}", self.message),
            _ => self.message.clone(),
        }
    }
}

fn failed_dir(message: &str) -> Option<&str> {
    message
        .strip_prefix("Failed to run in ")?
        .split_once(';')
        .map(|(dir, _)| dir)
}

fn report(root: &Path, config: Option<&Path>, dir: Option<&str>, files: usize) -> Result<Report> {
    let mut args = vec!["--format=json".to_owned(), "--force".to_owned()];
    args.push(dir.map_or_else(|| "--recursive".to_owned(), |dir| format!("--chdir={dir}")));
    if let Some(config) = config {
        args.push(format!("--config={}", config.display()));
    }
    let output = run_tool(
        &TFLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(files),
    )?;
    serde_json::from_slice(&output.stdout).map_err(|_| {
        let place = dir.map_or_else(String::new, |dir| format!(" in {dir}"));
        anyhow!("tflint failed{place}: {}", super::reason(&output))
    })
}

#[derive(Deserialize)]
struct Range {
    filename: String,
    start: Position,
    end: Position,
}

#[derive(Deserialize)]
struct Position {
    line: usize,
    column: usize,
}

const CONFIG: &str = ".tflint.hcl";

fn config_file(root: &Path, options: &TerraformLint) -> Result<Option<PathBuf>> {
    if let Some(value) = &options.config {
        let path = root.join(value);
        if !path.is_file() {
            bail!("tflint config {} does not exist", path.display());
        }
        return Ok(Some(path));
    }
    let default = root.join(CONFIG);
    Ok(default.is_file().then_some(default))
}

fn init_plugins(root: &Path, config: &Path, dir: Option<&str>) -> Result<()> {
    let text = std::fs::read_to_string(config)?;
    if !text.contains("plugin ") {
        return Ok(());
    }
    let mut args = vec![
        "--init".to_owned(),
        format!("--config={}", config.display()),
    ];
    args.extend(dir.map(|dir| format!("--chdir={dir}")));
    let output = run_tool(
        &TFLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(1),
    )?;
    if !output.status.success() {
        bail!(
            "tflint --init failed: {}{}",
            String::from_utf8_lossy(&output.stdout).trim(),
            super::reason(&output)
        );
    }
    Ok(())
}

fn position(root: &Path, range: &Range) -> (String, usize, usize, usize, usize) {
    (
        crate::engine::relative(root, &root.join(&range.filename)),
        range.start.line.max(1),
        range.start.column.max(1),
        range.end.line.max(1),
        range.end.column.max(1),
    )
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(crate) fn lint(root: &Path, files: &[PathBuf], options: &TerraformLint) -> Result<Linted> {
    let selected: HashSet<String> = files
        .iter()
        .map(|file| crate::engine::relative(root, file))
        .collect();
    let modules: BTreeSet<&str> = selected.iter().map(|file| dir_of(file)).collect();
    let (own, shared): (Vec<&str>, Vec<&str>) = modules.into_iter().partition(|dir| {
        options.config.is_none() && !dir.is_empty() && root.join(dir).join(CONFIG).is_file()
    });
    let mut linted = if shared.is_empty() {
        Linted::default()
    } else {
        let config = config_file(root, options)?;
        if let Some(config) = &config {
            init_plugins(root, config, None)?;
        }
        lint_modules(root, config.as_deref(), None, &selected, &shared)?
    };
    let ready: Vec<Result<PathBuf>> = own
        .iter()
        .map(|dir| {
            let config = root.join(dir).join(CONFIG);
            init_plugins(root, &config, Some(dir))?;
            Ok(config)
        })
        .collect();
    let results: Vec<Result<Linted>> = own
        .par_iter()
        .zip(ready)
        .map(|(dir, config)| lint_modules(root, Some(&config?), Some(dir), &selected, &[dir]))
        .collect();
    for (dir, result) in own.into_iter().zip(results) {
        match result {
            Ok(module) => {
                linted.found.extend(module.found);
                linted.failed.extend(module.failed);
            }
            Err(error) => linted.failed.push(FileFailure {
                tool: TFLINT.name,
                path: format!("{dir}/{CONFIG}"),
                reason: format!("{error:#}"),
            }),
        }
    }
    Ok(linted)
}

fn lint_modules(
    root: &Path,
    config: Option<&Path>,
    dir: Option<&str>,
    selected: &HashSet<String>,
    modules: &[&str],
) -> Result<Linted> {
    let report = report(root, config, dir, selected.len())?;
    let wanted = |path: &str| {
        modules.contains(&dir_of(path)) && (selected.contains(path) || !root.join(path).exists())
    };
    let mut linted = Linted::default();
    for issue in report.issues {
        let (path, line, column, end_line, end_column) = position(root, &issue.range);
        if !wanted(&path) {
            continue;
        }
        linted.found.push(Found {
            rule: format!("tflint/{}", issue.rule.name),
            severity: match issue.rule.severity.as_str() {
                "error" => Severity::Error,
                _ => Severity::Warn,
            },
            path,
            line,
            column,
            end_line,
            end_column,
            message: issue.message,
            fixes: Vec::new(),
        });
    }
    let mut problems = Vec::new();
    for problem in report.errors {
        let Some(failed) = failed_dir(&problem.message).filter(|_| problem.place().is_none())
        else {
            problems.push(problem);
            continue;
        };
        let module = failed.replace('\\', "/");
        let known = if module == "." { "" } else { &module };
        if !modules.contains(&known) {
            continue;
        }
        let errors = self::report(root, config, Some(failed), 1)?.errors;
        match errors.iter().find(|error| error.place().is_none()) {
            None if !errors.is_empty() => problems.extend(errors),
            error => linted.failed.push(FileFailure {
                tool: TFLINT.name,
                path: module,
                reason: error.unwrap_or(&problem).message.trim().to_owned(),
            }),
        }
    }
    for problem in problems {
        let Some(range) = problem.place() else {
            bail!("tflint failed: {}", problem.text());
        };
        let (path, line, column, end_line, end_column) = position(root, range);
        if !wanted(&path) {
            let stops = modules.contains(&dir_of(&path))
                || config.is_some_and(|config| crate::engine::relative(root, config) == path);
            if stops && linted.failed.iter().all(|failed| failed.path != path) {
                linted.failed.push(FileFailure {
                    tool: TFLINT.name,
                    reason: format!("line {line}: {}", problem.text()),
                    path,
                });
            }
            continue;
        }
        linted.found.push(Found {
            rule: "tflint/error".to_owned(),
            severity: Severity::Error,
            path,
            line,
            column,
            end_line,
            end_column,
            message: problem.text(),
            fixes: Vec::new(),
        });
    }
    Ok(linted)
}
