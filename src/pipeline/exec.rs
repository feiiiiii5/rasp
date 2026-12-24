use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;
use serde_json::value::RawValue;

use super::config::Step;
use super::graph::Node;
use crate::canonical::Canonical;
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
    let mut command = crate::child::rasp().context("cannot locate the rasp binary")?;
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
                .and_then(|value| report(value, &mut Rebase::new(ctx.root), &node.dir));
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

struct Rebase {
    root: PathBuf,
    files: HashMap<PathBuf, PathBuf>,
    canonical: Canonical,
}

impl Rebase {
    fn new(root: &Path) -> Self {
        Self {
            root: root.canonicalize().unwrap_or_else(|_| root.to_path_buf()),
            files: HashMap::new(),
            canonical: Canonical::default(),
        }
    }

    fn path(&mut self, path: &str, child_root: &Path) -> String {
        let candidate = Path::new(path);
        let absolute = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            child_root.join(candidate)
        };
        let Self {
            root,
            files,
            canonical,
        } = self;
        let resolved = files.entry(absolute).or_insert_with_key(|absolute| {
            canonical
                .entry(absolute)
                .unwrap_or_else(|_| absolute.clone())
        });
        resolved.strip_prefix(root).map_or_else(
            |_| path.replace('\\', "/"),
            |relative| relative.to_string_lossy().replace('\\', "/"),
        )
    }
}

fn failures(value: &Value) -> Vec<ToolFailure> {
    value
        .get("failed")
        .and_then(|failed| serde_json::from_value(failed.clone()).ok())
        .unwrap_or_default()
}

fn report(value: &Value, rebase: &mut Rebase, dir: &Path) -> Option<Vec<Diagnostic>> {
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
                d.path = rebase.path(&d.path, &child_root);
                d
            })
            .collect(),
    )
}

fn parse_fmt(output: &str, root: &Path, dir: &Path) -> Vec<Diagnostic> {
    let mut rebase = Rebase::new(root);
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
            path: rebase.path(path, base),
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

#[derive(Deserialize)]
struct Document<'a> {
    #[serde(borrow)]
    version: Option<&'a RawValue>,
    root: Option<String>,
    #[serde(borrow)]
    diagnostics: Option<&'a RawValue>,
    #[serde(borrow)]
    failed: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct RuffItem {
    code: Option<String>,
    filename: Option<String>,
    location: Option<Position>,
    end_location: Option<Position>,
    message: Option<String>,
    fix: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct Position {
    row: Option<u64>,
    column: Option<u64>,
}

#[derive(Deserialize)]
struct OxlintItem {
    code: Option<String>,
    filename: Option<String>,
    message: Option<String>,
    help: Option<String>,
    severity: Option<String>,
    labels: Option<Vec<Label>>,
}

#[derive(Deserialize)]
struct Label {
    span: Option<Span>,
}

#[derive(Deserialize)]
struct Span {
    line: Option<u64>,
    column: Option<u64>,
    length: Option<u64>,
}

fn number(value: Option<u64>) -> usize {
    value
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(1)
        .max(1)
}

pub(crate) fn resolve_links(diagnostics: &mut [Diagnostic], root: &Path) {
    let mut rebase = Rebase::new(root);
    for diagnostic in diagnostics {
        diagnostic.path = rebase.path(&diagnostic.path, root);
    }
}

pub(crate) fn parse_lint(
    stdout: &str,
    root: &Path,
    dir: &Path,
) -> Option<(Vec<Diagnostic>, Vec<ToolFailure>)> {
    let documents: Vec<&RawValue> = serde_json::Deserializer::from_str(stdout)
        .into_iter::<&RawValue>()
        .collect::<Result<_, _>>()
        .ok()?;
    if documents.is_empty() {
        return None;
    }
    let mut rebase = Rebase::new(root);
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for document in documents {
        let text = document.get();
        if text.starts_with('[') {
            let items: Vec<RuffItem> = serde_json::from_str(text).ok()?;
            found.extend(items.into_iter().map(|item| ruff(item, root, &mut rebase)));
            continue;
        }
        let object: Document<'_> = serde_json::from_str(text).ok()?;
        let diagnostics = object.diagnostics?.get();
        if object.version.is_some() {
            let child_root = object.root.map_or_else(|| dir.to_path_buf(), PathBuf::from);
            let items: Vec<Diagnostic> = serde_json::from_str(diagnostics).ok()?;
            found.extend(items.into_iter().map(|mut d| {
                d.path = rebase.path(&d.path, &child_root);
                d
            }));
            failed.extend(
                object
                    .failed
                    .and_then(|failed| serde_json::from_str::<Vec<ToolFailure>>(failed.get()).ok())
                    .unwrap_or_default(),
            );
        } else {
            let items: Vec<OxlintItem> = serde_json::from_str(diagnostics).ok()?;
            found.extend(items.into_iter().map(|item| oxlint(item, &mut rebase, dir)));
        }
    }
    Some((found, failed))
}

fn ruff(item: RuffItem, root: &Path, rebase: &mut Rebase) -> Diagnostic {
    let location = item.location.as_ref();
    let end = item.end_location.as_ref();
    Diagnostic {
        rule: format!("ruff/{}", item.code.as_deref().unwrap_or("syntax")),
        severity: Severity::Error,
        path: rebase.path(item.filename.as_deref().unwrap_or_default(), root),
        line: number(location.and_then(|l| l.row)),
        column: number(location.and_then(|l| l.column)),
        end_line: number(end.and_then(|l| l.row)),
        end_column: number(end.and_then(|l| l.column)),
        message: item.message.unwrap_or_default(),
        source: None,
        fixable: item.fix.is_some(),
    }
}

fn oxlint(item: OxlintItem, rebase: &mut Rebase, dir: &Path) -> Diagnostic {
    let span = item
        .labels
        .as_ref()
        .and_then(|labels| labels.first())
        .and_then(|label| label.span.as_ref());
    let line = number(span.and_then(|s| s.line));
    let column = number(span.and_then(|s| s.column));
    let length = span
        .and_then(|s| s.length)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let severity = match item.severity.as_deref() {
        Some("error") => Severity::Error,
        _ => Severity::Warn,
    };
    let mut message = item.message.unwrap_or_default();
    let filename = item
        .filename
        .filter(|name| !name.is_empty())
        .or_else(|| unopened(&message));
    if let Some(help) = &item.help {
        message.push_str(": ");
        message.push_str(help);
    }
    Diagnostic {
        rule: format!(
            "oxlint/{}",
            oxlint_rule(item.code.as_deref().unwrap_or("oxlint"))
        ),
        severity,
        path: rebase.path(filename.as_deref().unwrap_or_default(), dir),
        line,
        column,
        end_line: line,
        end_column: column + length,
        message,
        source: None,
        fixable: false,
    }
}

fn unopened(message: &str) -> Option<String> {
    let rest = message.strip_prefix("Failed to open file ")?;
    rest.rsplit_once(" with error \"")
        .map(|(path, _)| path.to_owned())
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

#[cfg(test)]
mod tests {
    use super::{Rebase, parse_lint};

    #[test]
    fn parse_lint_reads_ruff_oxlint_and_rasp_documents() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let ruff_file = root.join("a.py");
        let stdout = format!(
            concat!(
                "  [{{\"code\":\"F401\",\"filename\":{file},\"location\":{{\"row\":2,\"column\":8}},",
                "\"end_location\":{{\"row\":2,\"column\":10}},\"message\":\"unused\",\"fix\":{{\"edits\":[]}}}},",
                "{{\"code\":null,\"filename\":{file},\"location\":null,\"end_location\":null,\"message\":\"bad\",\"fix\":null}}]\n",
                "{{\"diagnostics\":[{{\"code\":\"eslint(no-debugger)\",\"filename\":\"b.js\",\"message\":\"no debugger\",",
                "\"help\":\"remove it\",\"severity\":\"error\",\"labels\":[{{\"span\":{{\"line\":3,\"column\":5,\"length\":8}}}}]}},",
                "{{\"message\":\"plain\",\"labels\":[]}}],\"number_of_files\":2}}\n",
                "{{\"version\":\"0.0.0\",\"diagnostics\":[{{\"rule\":\"lychee\",\"severity\":\"warn\",\"path\":\"c.md\",",
                "\"line\":1,\"column\":1,\"end_line\":1,\"end_column\":2,\"message\":\"dead link\"}}],",
                "\"failed\":[]}}\n"
            ),
            file = serde_json::to_string(&ruff_file.to_string_lossy()).unwrap()
        );
        let (found, failed) = parse_lint(&stdout, &root, &root).unwrap();
        assert!(failed.is_empty());
        let summary: Vec<String> = found
            .iter()
            .map(|d| {
                format!(
                    "{} {:?} {} {}:{}-{}:{} {} {}",
                    d.rule,
                    d.severity,
                    d.path,
                    d.line,
                    d.column,
                    d.end_line,
                    d.end_column,
                    d.message,
                    d.fixable
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                "ruff/F401 Error a.py 2:8-2:10 unused true",
                "ruff/syntax Error a.py 1:1-1:1 bad false",
                "oxlint/eslint/no-debugger Error b.js 3:5-3:13 no debugger: remove it false",
                "oxlint/oxlint Warn  1:1-1:1 plain false",
                "lychee Warn c.md 1:1-1:2 dead link false",
            ]
        );
        assert!(parse_lint("not json", &root, &root).is_none());
        assert!(parse_lint("{\"version\":\"1\"}", &root, &root).is_none());
    }

    #[test]
    fn rebase_reports_paths_relative_to_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::write(root.join("src/deep/a.js"), "").unwrap();
        let mut rebase = Rebase::new(&root);
        assert_eq!(rebase.path("src/deep/a.js", &root), "src/deep/a.js");
        let absolute = root.join("src/deep/a.js");
        assert_eq!(
            rebase.path(&absolute.to_string_lossy(), &root),
            "src/deep/a.js"
        );
        assert_eq!(rebase.path("src/deep/../deep/a.js", &root), "src/deep/a.js");
        assert_eq!(rebase.path("src/missing.js", &root), "src/missing.js");
    }

    #[cfg(unix)]
    #[test]
    fn rebase_follows_symlinked_directories_and_keeps_symlinked_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("real")).unwrap();
        std::fs::write(root.join("real/a.js"), "").unwrap();
        std::os::unix::fs::symlink(root.join("real/a.js"), root.join("link.js")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();
        let mut rebase = Rebase::new(&root);
        assert_eq!(rebase.path("link.js", &root), "link.js");
        assert_eq!(rebase.path("alias/a.js", &root), "real/a.js");
    }
}
