use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::tool_key::Key;
use super::{Found, run_tool};
use crate::diagnostic::Severity;

pub(crate) static SWIFTLINT: Tool = Tool {
    name: "swiftlint",
    version: "0.65.1",
    env: "RASP_SWIFTLINT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/realm/SwiftLint/releases/download/0.65.1/swiftlint_linux_amd64.zip",
            sha256: "caeed6f4a679c35539ffaf124f6c4ab4a8416917f7d8796279dc52b74026059d",
            archive: Archive::Zip,
            member: "swiftlint-static",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/realm/SwiftLint/releases/download/0.65.1/swiftlint_linux_arm64.zip",
            sha256: "9ffa52f478e6d8eb485d37d14715ffac90abc81c58f3370d598bf75be05605f8",
            archive: Archive::Zip,
            member: "swiftlint-static",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/realm/SwiftLint/releases/download/0.65.1/portable_swiftlint.zip",
            sha256: "c1e429b0599cf1b516f369a2d9ec04eaf0e436f3c12b637df8851fa52ff694d0",
            archive: Archive::Zip,
            member: "swiftlint",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/realm/SwiftLint/releases/download/0.65.1/portable_swiftlint.zip",
            sha256: "c1e429b0599cf1b516f369a2d9ec04eaf0e436f3c12b637df8851fa52ff694d0",
            archive: Archive::Zip,
            member: "swiftlint",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/realm/SwiftLint/releases/download/0.65.1/SwiftLint.amd64.zip",
            sha256: "7bc65a2eb0829cb16c358ec1725577b9dbd2bb987e924193f1e12f45b458e074",
            archive: Archive::Zip,
            member: "swiftlint.exe",
        },
    ],
};

pub(crate) fn is_swift(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "swift")
}

fn swift_format() -> Option<&'static PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            std::env::var_os("RASP_SWIFT_FORMAT")
                .map(PathBuf::from)
                .or_else(|| crate::child::on_path("swift-format"))
                .or_else(|| crate::child::on_path("swift"))
        })
        .as_ref()
}

pub(crate) fn format_identity(key: &mut Key, root: &Path) -> Option<()> {
    let binary = swift_format()?;
    key.binary(binary)?;
    let standalone = binary
        .file_stem()
        .is_some_and(|stem| stem.to_string_lossy().starts_with("swift-format"));
    let args: &[&str] = if standalone {
        &["--version"]
    } else {
        &["format", "--version"]
    };
    key.probe(binary, args, root)
}

pub(crate) fn can_format() -> bool {
    swift_format().is_some()
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let Some(binary) = swift_format() else {
        bail!("swift-format is not installed; install a Swift toolchain or set RASP_SWIFT_FORMAT");
    };
    let mut child = Command::new(binary)
        .arg("format")
        .arg(format!("--assume-filename={}", path.display()))
        .current_dir(path.parent().unwrap_or_else(|| Path::new(".")))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {}", binary.display()))?;
    let mut stdin = child.stdin.take().context("swift-format has no stdin")?;
    let input = text.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output()?;
    drop(writer.join());
    if !output.status.success() {
        bail!("{}", super::reason(&output));
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn failure(stderr: &[u8]) -> String {
    let message = String::from_utf8_lossy(stderr).trim().to_owned();
    if message.contains("sourcekitdInProc") {
        format!(
            "{message}\nSwiftLint needs SourceKit from a Swift toolchain; install Swift from https://www.swift.org/install so sourcekitdInProc is on PATH"
        )
    } else {
        message
    }
}

#[derive(Debug, Deserialize)]
struct Violation {
    character: Option<usize>,
    file: String,
    line: usize,
    reason: String,
    rule_id: String,
    severity: String,
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Result<usize> {
    let before: Vec<_> = files.iter().map(|f| std::fs::read(f).ok()).collect();
    for chunk in files.chunks(256) {
        let mut args = vec!["--fix".to_owned(), "--quiet".to_owned()];
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run_tool(&SWIFTLINT, &args, None, Some(root))?;
        if output.status.code().is_none_or(|code| code > 2) {
            bail!("swiftlint --fix failed: {}", failure(&output.stderr));
        }
    }
    Ok(files
        .iter()
        .zip(before)
        .filter(|(file, old)| std::fs::read(file).ok() != *old)
        .count())
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    lint_with(root, files, None)
}

pub(crate) fn lint_with(
    root: &Path,
    files: &[PathBuf],
    config: Option<&Path>,
) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let mut args = vec![
            "lint".to_owned(),
            "--reporter".to_owned(),
            "json".to_owned(),
            "--quiet".to_owned(),
        ];
        if let Some(config) = config {
            args.push("--config".to_owned());
            args.push(config.display().to_string());
        }
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run_tool(&SWIFTLINT, &args, None, Some(root))?;
        if output.stdout.is_empty() && output.status.code().is_none_or(|code| code > 2) {
            bail!("swiftlint failed: {}", failure(&output.stderr));
        }
        let violations: Vec<Violation> =
            serde_json::from_slice(&output.stdout).context("swiftlint printed invalid JSON")?;
        for violation in violations {
            let column = violation.character.unwrap_or(1);
            found.push(Found {
                rule: format!("swiftlint/{}", violation.rule_id),
                severity: if violation.severity == "Error" {
                    Severity::Error
                } else {
                    Severity::Warn
                },
                path: crate::engine::relative(root, Path::new(&violation.file)),
                line: violation.line,
                column,
                end_line: violation.line,
                end_column: column,
                message: violation.reason,
                fixes: Vec::new(),
            });
        }
    }
    Ok(found)
}
