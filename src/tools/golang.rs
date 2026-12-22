use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, anyhow, bail};
use rayon::prelude::*;

use super::Found;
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
        module.join(file)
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

fn vet_json(stdout: &str, stderr: &str) -> (String, Vec<String>) {
    let mut json = String::new();
    let mut other = Vec::new();
    let mut inside = false;
    for line in stdout.lines().chain(stderr.lines()) {
        if !inside && line.starts_with('{') {
            inside = true;
        }
        if inside {
            json.push_str(line);
            json.push('\n');
            if line.starts_with('}') {
                inside = false;
            }
        } else if !line.starts_with('#')
            && !line.starts_with("go: downloading ")
            && !line.trim().is_empty()
        {
            other.push(line.to_owned());
        }
    }
    (json, other)
}

fn vet(go: &Path, root: &Path, module: &Path, online: bool) -> Result<Vec<Found>> {
    let output = go_command(go, module, online)
        .args(["vet", "-json", "./..."])
        .output()
        .with_context(|| format!("cannot run {}", go.display()))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (json, other) = vet_json(&stdout, &stderr);
    if !output.status.success() && json.is_empty() {
        let message = other
            .first()
            .map_or_else(|| super::reason(&output), Clone::clone);
        bail!(
            "go vet failed in {}: {message}{}",
            module.display(),
            offline_hint(online, &stderr)
        );
    }
    let mut found = Vec::new();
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
    Ok(found)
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

pub(crate) fn lint(root: &Path, files: &[PathBuf], online: bool) -> Result<Vec<Found>> {
    let Some(go) = go_binary() else {
        return Ok(vet_without_go(root, files));
    };
    let mut found = Vec::new();
    for module in module_roots(files) {
        found.extend(vet(&go, root, &module, online)?);
        found.extend(tidy(&go, root, &module, online)?);
    }
    Ok(found)
}
