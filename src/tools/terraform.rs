use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool};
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
        || name.ends_with(".tftest.hcl")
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
    let mut formatted = String::from_utf8(output.stdout)?;
    if !text.ends_with('\n') && formatted.ends_with('\n') {
        _ = formatted.pop();
    }
    Ok(formatted)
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

fn module_errors(root: &Path, options: &TerraformLint, dir: &str) -> Result<Vec<Problem>> {
    let mut args: Vec<String> = tflint_args(root, options)?
        .into_iter()
        .filter(|arg| arg != "--recursive")
        .collect();
    args.push(format!("--chdir={dir}"));
    let output = run_tool(
        &TFLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(1),
    )?;
    let Ok(report) = serde_json::from_slice::<Report>(&output.stdout) else {
        bail!("tflint failed in {dir}: {}", super::reason(&output));
    };
    Ok(report.errors)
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

fn config_file(root: &Path, options: &TerraformLint) -> Result<Option<PathBuf>> {
    if let Some(value) = &options.config {
        let path = root.join(value);
        if !path.is_file() {
            bail!("tflint config {} does not exist", path.display());
        }
        return Ok(Some(path));
    }
    let default = root.join(".tflint.hcl");
    Ok(default.is_file().then_some(default))
}

pub(crate) fn tflint_args(root: &Path, options: &TerraformLint) -> Result<Vec<String>> {
    let mut args = vec![
        "--recursive".to_owned(),
        "--format=json".to_owned(),
        "--force".to_owned(),
    ];
    if let Some(config) = config_file(root, options)? {
        args.push(format!("--config={}", config.display()));
    }
    Ok(args)
}

fn init_plugins(root: &Path, options: &TerraformLint) -> Result<()> {
    let Some(config) = config_file(root, options)? else {
        return Ok(());
    };
    let text = std::fs::read_to_string(&config)?;
    if !text.contains("plugin ") {
        return Ok(());
    }
    let args = [
        "--init".to_owned(),
        format!("--config={}", config.display()),
    ];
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

pub(crate) fn lint(root: &Path, files: &[PathBuf], options: &TerraformLint) -> Result<Vec<Found>> {
    init_plugins(root, options)?;
    let args = tflint_args(root, options)?;
    let output = run_tool(
        &TFLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(files.len()),
    )?;
    let Ok(report) = serde_json::from_slice::<Report>(&output.stdout) else {
        bail!("tflint failed: {}", super::reason(&output));
    };
    let selected: std::collections::HashSet<String> = files
        .iter()
        .map(|file| crate::engine::relative(root, file))
        .collect();
    let modules: std::collections::HashSet<String> = selected
        .iter()
        .map(|file| file.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned())
        .collect();
    let wanted = |path: &str| {
        selected.contains(path)
            || (!root.join(path).exists()
                && modules.contains(path.rsplit_once('/').map_or("", |(dir, _)| dir)))
    };
    let mut found = Vec::new();
    for issue in report.issues {
        let (path, line, column, end_line, end_column) = position(root, &issue.range);
        if !wanted(&path) {
            continue;
        }
        found.push(Found {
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
        match (&problem.range, failed_dir(&problem.message)) {
            (None, Some(dir)) => {
                let errors = module_errors(root, options, dir)?;
                if errors.is_empty() {
                    bail!("tflint failed: {}", problem.message);
                }
                problems.extend(errors);
            }
            _ => problems.push(problem),
        }
    }
    for problem in problems {
        let Some(range) = problem.range.as_ref() else {
            bail!("tflint failed: {}", problem.message);
        };
        let (path, line, column, end_line, end_column) = position(root, range);
        if !wanted(&path) {
            continue;
        }
        found.push(Found {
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
    Ok(found)
}
