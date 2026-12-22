use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool};
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GoFormat {
    #[serde(default)]
    simplify: bool,
}
use crate::diagnostic::Severity;

pub(crate) static GOFMT: Tool = Tool {
    name: "gofmt",
    version: "1.27.5",
    env: "RASP_GOFMT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://go.dev/dl/go1.27.5.linux-amd64.tar.gz",
            sha256: "174b28eaedab04ef98bf14ee72d24122d14f66fcde618c76028b61d9f88fff91",
            archive: Archive::TarGz,
            member: "go/bin/gofmt",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://go.dev/dl/go1.27.5.linux-arm64.tar.gz",
            sha256: "6646f0fca41f88090aef3ebbfc2b93a80b33c329f16f8a140302809eea0ebbdb",
            archive: Archive::TarGz,
            member: "go/bin/gofmt",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://go.dev/dl/go1.27.5.darwin-amd64.tar.gz",
            sha256: "830cfc7aa9cac957f03908131bee2a0e0e5d5b22f1596e2b5dcdd8740e1ee597",
            archive: Archive::TarGz,
            member: "go/bin/gofmt",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://go.dev/dl/go1.27.5.darwin-arm64.tar.gz",
            sha256: "fc3e42ad253316ca380b8c79650e5949a2070035240bcba14020400eef19d2b0",
            archive: Archive::TarGz,
            member: "go/bin/gofmt",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://go.dev/dl/go1.27.5.windows-amd64.zip",
            sha256: "d32fac0b088b92c35df5c230fd5e8a71f3b68c5196c5c53dd349cbcb989e1847",
            archive: Archive::Zip,
            member: "go/bin/gofmt.exe",
        },
    ],
};

pub(crate) fn is_go(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "go")
}

pub(crate) fn is_go_mod(name: &str) -> bool {
    name == "go.mod"
}

pub(crate) fn format(path: &Path, text: &str, options: &GoFormat) -> Result<String> {
    let mut args = Vec::new();
    if options.simplify {
        args.push("-s".to_owned());
    }
    let output = run_tool(
        &GOFMT,
        &args,
        Some(text),
        path.parent(),
        crate::child::Limits::per_file(1),
    )?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr)
            .trim()
            .replace("<standard input>", &path.display().to_string());
        bail!("{message}");
    }
    Ok(String::from_utf8(output.stdout)?)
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
        let error = other.iter().find(|line| {
            !matches!(
                line.as_str(),
                r#"go: warning: "./..." matched no packages"# | "no packages to vet"
            )
        });
        // An empty module is a successful no-op for lint, not an engine failure.
        // Do not swallow another diagnostic printed alongside the warning.
        if output.status.code() == Some(1) && !other.is_empty() && error.is_none() {
            return Ok(Vec::new());
        }
        let message = error
            .or_else(|| other.first())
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
            offline_hint(online, &message)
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

pub(crate) fn lint(root: &Path, files: &[PathBuf], online: bool) -> Result<Vec<Found>> {
    let Some(go) = go_binary() else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for module in module_roots(files) {
        found.extend(vet(&go, root, &module, online)?);
        found.extend(tidy(&go, root, &module, online)?);
    }
    Ok(found)
}
