use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use serde_json::Value;

use super::config::Step;
use super::graph::Node;
use crate::diagnostic::{Diagnostic, Severity};
use crate::engine::ToolFailure;

#[derive(Debug, Clone)]
pub(crate) struct Finished {
    pub(crate) success: bool,
    pub(crate) code: Option<i32>,
    pub(crate) log: String,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) failed: Vec<ToolFailure>,
    pub(crate) duration: Duration,
}

#[derive(Debug)]
pub(crate) struct Context<'a> {
    pub(crate) root: &'a Path,
    pub(crate) affected: Option<&'a str>,
}

#[derive(Debug)]
struct Captured {
    code: Option<i32>,
    output: String,
}

fn capture(mut command: Command) -> Result<Captured> {
    let (mut reader, writer) = std::io::pipe().context("cannot create a pipe")?;
    _ = command
        .stdin(std::process::Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let mut child = command.spawn().context("cannot start the task")?;
    drop(command);
    let mut bytes = Vec::new();
    _ = reader.read_to_end(&mut bytes)?;
    let status = child.wait()?;
    Ok(Captured {
        code: status.code(),
        output: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

#[derive(Debug)]
struct Split {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn split(mut command: Command) -> Result<Split> {
    let output = command
        .stdin(std::process::Stdio::null())
        .output()
        .context("cannot start rasp")?;
    Ok(Split {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn base_env(command: &mut Command, node: &Node, ctx: &Context<'_>) {
    _ = command
        .current_dir(&node.dir)
        .env("RASP_TASK", &node.task)
        .env("RASP_TASK_ID", &node.id)
        .env("RASP_ROOT", ctx.root);
    if let Some(package) = &node.package {
        _ = command
            .env("RASP_PACKAGE", package)
            .env("RASP_PACKAGE_DIR", &node.dir);
    }
    for (key, value) in &node.spec.env {
        _ = command.env(key, value);
    }
}

fn rasp(node: &Node, ctx: &Context<'_>) -> Result<Command> {
    let exe = std::env::current_exe().context("cannot locate the rasp binary")?;
    let mut command = Command::new(exe);
    base_env(&mut command, node, ctx);
    _ = command
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY");
    Ok(command)
}

pub(crate) fn run(node: &Node, ctx: &Context<'_>) -> Result<Finished> {
    let started = Instant::now();
    let step = match (&node.spec.run, node.spec.step) {
        (Some(script), _) => {
            let mut command = Command::new(crate::hooks::run::shell());
            _ = command.arg("-c").arg(script);
            base_env(&mut command, node, ctx);
            let captured = capture(command)?;
            StepResult::plain(captured.code, captured.output)
        }
        (None, Some(step)) => builtin(step, node, ctx)?,
        (None, None) => StepResult::plain(Some(0), String::new()),
    };
    let errors = step
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error);
    Ok(Finished {
        success: step.code == Some(0) && !errors && step.failed.is_empty(),
        code: step.code,
        log: step.log,
        diagnostics: step.diagnostics,
        failed: step.failed,
        duration: started.elapsed(),
    })
}

fn affected_arg(step: Step, node: &Node, ctx: &Context<'_>) -> Option<String> {
    if node.package.is_some() || !step.honors_affected() {
        return None;
    }
    ctx.affected.map(|base| format!("--affected={base}"))
}

struct StepResult {
    code: Option<i32>,
    log: String,
    diagnostics: Vec<Diagnostic>,
    failed: Vec<ToolFailure>,
}

impl StepResult {
    const fn plain(code: Option<i32>, log: String) -> Self {
        Self {
            code,
            log,
            diagnostics: Vec::new(),
            failed: Vec::new(),
        }
    }
}

fn builtin(step: Step, node: &Node, ctx: &Context<'_>) -> Result<StepResult> {
    let affected = affected_arg(step, node, ctx);
    match step {
        Step::Check | Step::Spell | Step::Env | Step::Schema => {
            let mut command = rasp(node, ctx)?;
            match step {
                Step::Env => _ = command.args(["env", "check"]),
                Step::Schema => _ = command.args(["schema", "validate"]),
                _ => _ = command.arg(step.name()),
            }
            _ = command
                .args(["--format", "json"])
                .args(affected.iter())
                .args(&node.spec.args);
            let out = split(command)?;
            let value: Option<Value> = serde_json::from_str(out.stdout.trim()).ok();
            let diagnostics = value
                .as_ref()
                .and_then(|value| report(value, ctx.root, &node.dir));
            let mut log = out.stderr;
            if diagnostics.is_none() {
                log.insert_str(0, &out.stdout);
            }
            Ok(StepResult {
                code: out.code,
                log,
                diagnostics: diagnostics.unwrap_or_default(),
                failed: value.as_ref().map_or_else(Vec::new, failures),
            })
        }
        Step::Fmt => {
            let mut command = rasp(node, ctx)?;
            _ = command
                .args(["fmt", "--check"])
                .args(affected.iter())
                .args(&node.spec.args);
            let captured = capture(command)?;
            let diagnostics = parse_fmt(&captured.output, ctx.root, &node.dir);
            Ok(StepResult {
                diagnostics,
                ..StepResult::plain(captured.code, captured.output)
            })
        }
        Step::Lint if node.spec.args.is_empty() => {
            let mut command = rasp(node, ctx)?;
            _ = command
                .env(crate::cli::LINT_JSON, "1")
                .arg("lint")
                .args(affected.iter());
            let out = split(command)?;
            let mut log = String::new();
            let (diagnostics, failed) = parse_lint(&out.stdout, ctx.root, &node.dir)
                .unwrap_or_else(|| {
                    log.push_str(&out.stdout);
                    (Vec::new(), Vec::new())
                });
            log.push_str(&quiet_stderr(&out.stderr));
            Ok(StepResult {
                code: out.code,
                log,
                diagnostics,
                failed,
            })
        }
        Step::Audit => {
            let mut command = rasp(node, ctx)?;
            _ = command
                .args(["audit", "web", "--format", "pretty"])
                .args(&node.spec.args);
            let captured = capture(command)?;
            Ok(StepResult::plain(captured.code, captured.output))
        }
        Step::Lint | Step::Loc => {
            let mut command = rasp(node, ctx)?;
            _ = command.arg(step.name());
            if step == Step::Lint {
                _ = command.args(affected.iter());
            }
            _ = command.args(&node.spec.args);
            let captured = capture(command)?;
            Ok(StepResult::plain(captured.code, captured.output))
        }
    }
}

fn quiet_stderr(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|line| !line.contains("No Python files found"))
        .fold(String::new(), |mut text, line| {
            text.push_str(line);
            text.push('\n');
            text
        })
}

pub(crate) fn rebase(path: &str, child_root: &Path, root: &Path) -> String {
    let candidate = Path::new(path);
    let absolute = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        child_root.join(candidate)
    };
    let absolute = absolute.canonicalize().unwrap_or(absolute);
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    absolute.strip_prefix(&root).map_or_else(
        |_| path.replace('\\', "/"),
        |relative| relative.to_string_lossy().replace('\\', "/"),
    )
}

fn failures(value: &Value) -> Vec<ToolFailure> {
    value
        .get("failed")
        .and_then(|failed| serde_json::from_value(failed.clone()).ok())
        .unwrap_or_default()
}

fn report(value: &Value, root: &Path, dir: &Path) -> Option<Vec<Diagnostic>> {
    let child_root = value
        .get("root")
        .and_then(Value::as_str)
        .map_or_else(|| dir.to_path_buf(), PathBuf::from);
    let diagnostics: Vec<Diagnostic> =
        serde_json::from_value(value.get("diagnostics")?.clone()).ok()?;
    Some(
        diagnostics
            .into_iter()
            .map(|mut d| {
                d.path = rebase(&d.path, &child_root, root);
                d
            })
            .collect(),
    )
}

fn parse_fmt(output: &str, root: &Path, dir: &Path) -> Vec<Diagnostic> {
    let mut found = Vec::new();
    let mut ruff_pending = false;
    for line in output.lines() {
        let trimmed = line.trim();
        let mut position = (1, 1);
        let path = if trimmed.starts_with("unformatted:") {
            ruff_pending = true;
            continue;
        } else if let Some(rest) = trimmed.strip_prefix("--> ").filter(|_| ruff_pending) {
            ruff_pending = false;
            let mut parts = rest.rsplitn(3, ':');
            let column = parts.next().and_then(|c| c.parse().ok());
            let row = parts.next().and_then(|r| r.parse().ok());
            match (row, column, parts.next()) {
                (Some(row), Some(column), Some(path)) => {
                    position = (row, column);
                    path
                }
                _ => rest,
            }
        } else if let Some(rest) = trimmed.strip_prefix("Would reformat: ") {
            rest.trim()
        } else if let Some(rest) = trimmed.strip_prefix("would reformat ") {
            rest.split("  ").next().unwrap_or(rest).trim()
        } else {
            continue;
        };
        let from_dir = dir.join(path);
        let base = if from_dir.exists() { dir } else { root };
        found.push(Diagnostic {
            rule: "fmt".to_owned(),
            severity: Severity::Error,
            path: rebase(path, base, root),
            line: position.0,
            column: position.1,
            end_line: position.0,
            end_column: position.1,
            message: "File is not formatted; run `rasp fmt`".to_owned(),
            source: None,
            fixable: true,
        });
    }
    found
}

fn number(value: Option<&Value>) -> usize {
    value
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(1)
        .max(1)
}

pub(crate) fn parse_lint(
    stdout: &str,
    root: &Path,
    dir: &Path,
) -> Option<(Vec<Diagnostic>, Vec<ToolFailure>)> {
    let documents: Vec<Value> = serde_json::Deserializer::from_str(stdout)
        .into_iter::<Value>()
        .collect::<Result<_, _>>()
        .ok()?;
    if documents.is_empty() {
        return None;
    }
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for document in &documents {
        match document {
            Value::Array(items) => found.extend(ruff(items, root)),
            _ if document.get("version").is_some() => {
                found.extend(report(document, root, dir)?);
                failed.extend(failures(document));
            }
            _ => found.extend(oxlint(document, root, dir)?),
        }
    }
    Some((found, failed))
}

fn ruff(items: &[Value], root: &Path) -> Vec<Diagnostic> {
    items
        .iter()
        .map(|item| {
            let code = item.get("code").and_then(Value::as_str).unwrap_or("syntax");
            let location = item.get("location");
            let end = item.get("end_location");
            Diagnostic {
                rule: format!("ruff/{code}"),
                severity: Severity::Error,
                path: rebase(
                    item.get("filename")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                    root,
                    root,
                ),
                line: number(location.and_then(|l| l.get("row"))),
                column: number(location.and_then(|l| l.get("column"))),
                end_line: number(end.and_then(|l| l.get("row"))),
                end_column: number(end.and_then(|l| l.get("column"))),
                message: item
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                source: None,
                fixable: item.get("fix").is_some_and(|fix| !fix.is_null()),
            }
        })
        .collect()
}

fn oxlint(value: &Value, root: &Path, dir: &Path) -> Option<Vec<Diagnostic>> {
    let items = value.get("diagnostics")?.as_array()?;
    Some(
        items
            .iter()
            .map(|item| {
                let label = item
                    .get("labels")
                    .and_then(Value::as_array)
                    .and_then(|labels| labels.first())
                    .and_then(|label| label.get("span"));
                let line = number(label.and_then(|s| s.get("line")));
                let column = number(label.and_then(|s| s.get("column")));
                let length = label
                    .and_then(|s| s.get("length"))
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(0);
                let code = item.get("code").and_then(Value::as_str).unwrap_or("oxlint");
                let severity = match item.get("severity").and_then(Value::as_str) {
                    Some("error") => Severity::Error,
                    _ => Severity::Warn,
                };
                let mut message = item
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if let Some(help) = item.get("help").and_then(Value::as_str) {
                    message.push_str(": ");
                    message.push_str(help);
                }
                Diagnostic {
                    rule: format!("oxlint/{}", oxlint_rule(code)),
                    severity,
                    path: rebase(
                        item.get("filename")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        dir,
                        root,
                    ),
                    line,
                    column,
                    end_line: line,
                    end_column: column + length,
                    message,
                    source: None,
                    fixable: false,
                }
            })
            .collect(),
    )
}

fn oxlint_rule(code: &str) -> String {
    match code.split_once('(') {
        Some((plugin, rest)) => format!(
            "{}/{}",
            plugin.trim_start_matches("eslint-plugin-"),
            rest.trim_end_matches(')')
        ),
        None => code.to_owned(),
    }
}
