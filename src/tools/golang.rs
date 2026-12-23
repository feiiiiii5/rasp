use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, anyhow, bail};
use rayon::prelude::*;

use super::lint_cache::Linted;
use super::{FileFailure, Found, Linter};
use crate::diagnostic::Severity;

#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GoFormat {
    #[serde(default)]
    simplify: bool,
}

pub(crate) fn is_go(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "go")
}

pub(crate) fn is_go_mod(name: &str) -> bool {
    name == "go.mod"
}

pub(crate) fn format(path: &Path, text: &str, options: &GoFormat) -> Result<String> {
    let options = rasp_go::Options {
        simplify: options.simplify,
    };
    rasp_go::format(text, options).map_err(|error| match error {
        rasp_go::FormatError::Syntax(error) => anyhow!("{}:{error}", path.display()),
        error => anyhow!(error),
    })
}

pub(crate) fn available() -> bool {
    go_binary().is_some()
}

fn go_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_GO") {
        return Some(PathBuf::from(path));
    }
    let name = if cfg!(windows) { "go.exe" } else { "go" };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

fn module_roots(files: &[PathBuf]) -> BTreeSet<PathBuf> {
    files
        .iter()
        .filter_map(|file| {
            file.ancestors()
                .skip(1)
                .find(|dir| dir.join("go.mod").is_file())
                .map(Path::to_path_buf)
        })
        .collect()
}

fn position(root: &Path, module: &Path, posn: &str) -> Option<(String, usize, usize)> {
    let mut parts = posn.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    let file = PathBuf::from(parts.next()?);
    let file = if file.is_absolute() {
        file
    } else {
        let mut path = module.to_path_buf();
        for part in file.components() {
            match part {
                Component::ParentDir => _ = path.pop(),
                Component::CurDir => {}
                part => path.push(part),
            }
        }
        path
    };
    Some((crate::engine::relative(root, &file), line, column))
}

fn go_command(go: &Path, module: &Path, online: bool) -> Command {
    let mut command = Command::new(go);
    _ = command.current_dir(module);
    if !online {
        _ = command.env("GOPROXY", "off").env("GOTOOLCHAIN", "local");
    }
    command
}

const COMPILE: &str = "govet/compile";

#[derive(Default)]
struct VetOutput {
    json: String,
    compile: Vec<String>,
    other: Vec<String>,
}

fn vet_output(stdout: &str, stderr: &str) -> VetOutput {
    let mut output = VetOutput::default();
    let mut inside = false;
    let mut package = false;
    for line in stdout
        .lines()
        .chain(stderr.lines())
        .filter(|line| *line != "{}")
    {
        if !inside && line.starts_with('{') {
            inside = true;
            package = false;
        }
        if inside {
            output.json.push_str(line);
            output.json.push('\n');
            if line.starts_with('}') {
                inside = false;
            }
        } else if line.starts_with('#') {
            package = true;
            output.compile.push(line.to_owned());
        } else if line.starts_with("go: downloading ") || line.trim().is_empty() {
        } else if package {
            output.compile.push(line.to_owned());
        } else {
            output.other.push(line.to_owned());
        }
    }
    output
}

fn is_inside(rel: &str) -> bool {
    Path::new(rel)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
}

fn compile_error(root: &Path, module: &Path, line: &str) -> Option<Found> {
    let error = line.strip_prefix("vet: ").unwrap_or(line);
    let (posn, message) = error.split_once(": ")?;
    let (path, line, column) = position(root, module, posn)?;
    is_inside(&path).then(|| Found {
        rule: COMPILE.to_owned(),
        severity: Severity::Error,
        path,
        line,
        column,
        end_line: line,
        end_column: column,
        message: message.to_owned(),
        fixes: Vec::new(),
    })
}

fn is_excerpt(line: &str) -> bool {
    line.trim_start_matches(|c: char| c.is_whitespace() || c.is_ascii_digit())
        .starts_with('|')
        || line.trim_start().starts_with("from ")
}

fn is_remark(line: &str) -> bool {
    line.split_once(": ").is_some_and(|(_, message)| {
        message.starts_with("warning: ") || message.starts_with("note: ")
    })
}

fn compile_errors(root: &Path, module: &Path, lines: &[String]) -> (Vec<Found>, Option<String>) {
    let mut found: Vec<Found> = Vec::new();
    let mut unread = None;
    let mut heading = None;
    let mut remark = false;
    for line in lines {
        if line.starts_with(char::is_whitespace) && remark {
            continue;
        }
        remark = is_remark(line);
        if remark {
            heading = None;
        } else if line.starts_with('#') {
            unread = unread.or_else(|| heading.take());
        } else if let Some(error) = compile_error(root, module, line) {
            heading = None;
            found.push(error);
        } else if line.starts_with(char::is_whitespace) {
            if let Some(last) = found.last_mut()
                && !is_excerpt(line)
            {
                last.message.push_str("; ");
                last.message.push_str(line.trim());
            }
        } else if line.starts_with("In file included from ") || line.ends_with(':') {
            heading = heading.or_else(|| Some(line.clone()));
        } else if line != "too many errors"
            && line != "compilation terminated."
            && !line.ends_with(" generated.")
        {
            unread = unread.or_else(|| Some(line.clone()));
        }
    }
    (found, unread.or(heading))
}

struct Vetted {
    found: Vec<Found>,
    broken: Option<anyhow::Error>,
}

fn vet(go: &Path, root: &Path, module: &Path, online: bool) -> Result<Vetted> {
    let output = go_command(go, module, online)
        .args(["vet", "-json", "./..."])
        .output()
        .with_context(|| format!("cannot run {}", go.display()))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let VetOutput {
        json,
        compile,
        other,
    } = vet_output(&stdout, &stderr);
    let (mut found, unread) = compile_errors(root, module, &compile);
    let failed = |message: String| {
        anyhow!(
            "go vet failed in {}: {message}{}",
            module.display(),
            offline_hint(online, &stderr)
        )
    };
    let nothing_read = json.is_empty() && found.is_empty();
    if !output.status.success() && nothing_read {
        let error = other.iter().find(|line| {
            !matches!(
                line.as_str(),
                r#"go: warning: "./..." matched no packages"# | "no packages to vet"
            )
        });
        // An empty module is a successful no-op, but never hide compiler
        // output or other diagnostics printed alongside the notice.
        if output.status.code() == Some(1)
            && !other.is_empty()
            && error.is_none()
            && compile.is_empty()
        {
            return Ok(Vetted {
                found,
                broken: None,
            });
        }
        let message = error
            .or(unread.as_ref())
            .or_else(|| other.first())
            .map_or_else(|| super::reason(&output), Clone::clone);
        return Err(failed(message));
    }
    let broken = unread.filter(|_| !output.status.success()).map(failed);
    let stream = serde_json::Deserializer::from_str(&json).into_iter::<serde_json::Value>();
    for value in stream {
        let Ok(value) = value else {
            bail!(
                "go vet printed output rasp cannot read in {}: {}",
                module.display(),
                other.first().map_or("no message", String::as_str)
            );
        };
        let Some(packages) = value.as_object() else {
            continue;
        };
        for analyzers in packages.values().filter_map(serde_json::Value::as_object) {
            for (analyzer, items) in analyzers {
                for item in items.as_array().into_iter().flatten() {
                    let Some((path, line, column)) = item["posn"]
                        .as_str()
                        .and_then(|posn| position(root, module, posn))
                    else {
                        continue;
                    };
                    found.push(Found {
                        rule: format!("govet/{analyzer}"),
                        severity: Severity::Error,
                        path,
                        line,
                        column,
                        end_line: line,
                        end_column: column,
                        message: item["message"].as_str().unwrap_or_default().to_owned(),
                        fixes: Vec::new(),
                    });
                }
            }
        }
    }
    Ok(Vetted { found, broken })
}

fn tidy(go: &Path, root: &Path, module: &Path, online: bool) -> Result<Option<Found>> {
    let output = go_command(go, module, online)
        .args(["mod", "tidy", "-diff"])
        .output()
        .with_context(|| format!("cannot run {}", go.display()))?;
    if output.status.success() {
        return Ok(None);
    }
    if output.stdout.is_empty() {
        let message = super::reason(&output);
        bail!(
            "go mod tidy failed in {}: {message}{}",
            module.display(),
            offline_hint(online, &String::from_utf8_lossy(&output.stderr))
        );
    }
    Ok(Some(Found {
        rule: "gomod/tidy".to_owned(),
        severity: Severity::Error,
        path: crate::engine::relative(root, &module.join("go.mod")),
        line: 1,
        column: 1,
        end_line: 1,
        end_column: 1,
        message: "go.mod or go.sum is not tidy; run `go mod tidy`".to_owned(),
        fixes: Vec::new(),
    }))
}

fn offline_hint(online: bool, message: &str) -> &'static str {
    if !online && (message.contains("GOPROXY=off") || message.contains("GOTOOLCHAIN=local")) {
        "; rasp lint runs Go offline, so run `go mod download` first or pass --online"
    } else {
        ""
    }
}

fn is_vetted(module: &Path, dir: &Path) -> bool {
    dir.strip_prefix(module).is_ok_and(|dir| {
        dir.components().all(|part| {
            let name = part.as_os_str().to_string_lossy();
            !name.starts_with(['.', '_']) && name != "testdata" && name != "vendor"
        })
    })
}

fn package_dirs(files: &[PathBuf]) -> BTreeSet<&Path> {
    files
        .iter()
        .filter(|file| file.extension().is_some_and(|extension| extension == "go"))
        .filter_map(|file| {
            let dir = file.parent()?;
            let module = dir.ancestors().find(|dir| dir.join("go.mod").is_file())?;
            is_vetted(module, dir).then_some(dir)
        })
        .collect()
}

fn go_sources(dir: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_go(&name) && entry.path().is_file() {
            sources.push((name, std::fs::read_to_string(entry.path())?));
        }
    }
    sources.sort();
    Ok(sources)
}

fn vet_package(root: &Path, dir: &Path) -> Vec<Found> {
    let Ok(texts) = go_sources(dir) else {
        return Vec::new();
    };
    let sources: Vec<_> = texts
        .iter()
        .map(|(name, text)| rasp_go::Source { name, text })
        .collect();
    rasp_go::vet(&sources)
        .into_iter()
        .map(|finding| Found {
            rule: format!("govet/{}", finding.analyzer),
            severity: Severity::Error,
            path: crate::engine::relative(root, &dir.join(&finding.file)),
            line: finding.line,
            column: finding.column,
            end_line: finding.line,
            end_column: finding.column,
            message: finding.message,
            fixes: Vec::new(),
        })
        .collect()
}

fn vet_without_go(root: &Path, files: &[PathBuf]) -> Vec<Found> {
    package_dirs(files)
        .into_par_iter()
        .flat_map_iter(|dir| vet_package(root, dir))
        .collect()
}

pub(crate) fn lint(root: &Path, files: &[PathBuf], online: bool) -> Result<Linted> {
    let Some(go) = go_binary() else {
        return Ok(vet_without_go(root, files).into());
    };
    let mut found = Vec::new();
    let mut failures = Vec::new();
    let mut vetted = false;
    for module in module_roots(files) {
        let checked = vet(&go, root, &module, online).and_then(|vet| {
            found.extend(vet.found);
            failures.extend(vet.broken.map(|error| (module.clone(), error)));
            vetted = true;
            tidy(&go, root, &module, online)
        });
        match checked {
            Ok(untidy) => found.extend(untidy),
            Err(error) => failures.push((module, error)),
        }
    }
    if !vetted && !failures.is_empty() {
        return Err(failures.swap_remove(0).1);
    }
    let mut seen = HashSet::new();
    found.retain(|found| {
        found.rule != COMPILE
            || seen.insert((
                found.path.clone(),
                found.line,
                found.column,
                found.message.clone(),
            ))
    });
    let mut linted = Linted::from(found);
    linted.failed = failures
        .into_iter()
        .map(|(module, error)| FileFailure {
            tool: Linter::Govet.tool(),
            path: crate::engine::relative(root, &module.join("go.mod")),
            reason: format!("{error:#}"),
        })
        .collect();
    Ok(linted)
}
