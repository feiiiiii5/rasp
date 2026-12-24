use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::Deserialize;

use super::lint_cache::Linted;
use super::managed::{Archive, Asset, Tool};
use super::relative::Relative;
use super::tool_key::Key;
use super::{Crashed, Found, run_tool};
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

static NOTES: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

pub(crate) fn take_notes() -> BTreeSet<String> {
    std::mem::take(
        &mut *NOTES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

fn swiftformat_config(path: &Path) -> Option<PathBuf> {
    let path = std::path::absolute(path).ok()?;
    let find = |name: &str| {
        path.ancestors()
            .skip(1)
            .map(|dir| dir.join(name))
            .find(|config| config.is_file())
    };
    find(".swiftformat").filter(|_| find(".swift-format").is_none())
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    if let Some(config) = swiftformat_config(path) {
        _ = NOTES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(format!(
                "left the Swift files under {} as they are, because .swiftformat configures SwiftFormat and rasp formats with swift-format; add a .swift-format file to format them",
                config.parent().unwrap_or(&config).display()
            ));
        return Ok(text.to_owned());
    }
    if !text.starts_with("#!") {
        return format_code(path, text);
    }
    let (shebang, rest) = text.split_once('\n').unwrap_or((text, ""));
    let formatted = format_code(path, &format!("\n{rest}"))?;
    let formatted = formatted.trim_start_matches('\n');
    if formatted == rest.trim_start() && rest.contains("// swift-format-ignore-file") {
        return Ok(text.to_owned());
    }
    let gap = if rest.trim_start_matches([' ', '\t', '\r']).starts_with('\n') {
        "\n\n"
    } else {
        "\n"
    };
    let shebang = shebang.trim_end();
    Ok(if formatted.is_empty() {
        format!("{shebang}\n")
    } else {
        format!("{shebang}{gap}{formatted}")
    })
}

fn format_code(path: &Path, text: &str) -> Result<String> {
    let Some(binary) = swift_format() else {
        bail!("swift-format is not installed; install a Swift toolchain or set RASP_SWIFT_FORMAT");
    };
    let mut command = Command::new(binary);
    _ = command
        .arg("format")
        .arg(format!("--assume-filename={}", path.display()))
        .current_dir(path.parent().unwrap_or_else(|| Path::new(".")));
    let output = crate::child::output(&mut command, Some(text), crate::child::Limits::per_file(1))
        .with_context(|| format!("cannot run {}", binary.display()))?;
    if !output.status.success() {
        bail!("{}", super::reason_from(&output, ": error: "));
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn failure(stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    let message = super::message::message(&stderr);
    if stderr.contains("sourcekitdInProc") {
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
    #[serde(default)]
    file: String,
    line: Option<usize>,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    rule_id: String,
    #[serde(default)]
    severity: String,
}

fn findings(root: &Path, stdout: &[u8]) -> Result<Vec<Found>> {
    let violations: Vec<Violation> =
        serde_json::from_slice(stdout).context("swiftlint printed invalid JSON")?;
    let mut relative = Relative::new(root);
    Ok(violations
        .into_iter()
        .map(|violation| {
            let path = relative.path(Path::new(&violation.file));
            let line = violation.line.unwrap_or(1).max(1);
            let column = violation.character.unwrap_or(1).max(1);
            Found {
                rule: format!("swiftlint/{}", violation.rule_id),
                severity: if violation.severity == "Error" {
                    Severity::Error
                } else {
                    Severity::Warn
                },
                path,
                line,
                column,
                end_line: line,
                end_column: column,
                message: violation.reason,
                fixes: Vec::new(),
            }
        })
        .collect())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Scope {
    included: Option<Paths>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Paths {
    One(String),
    Many(Vec<String>),
}

impl Paths {
    fn matcher(self) -> Option<GlobSet> {
        let paths = match self {
            Self::One(path) => vec![path],
            Self::Many(paths) => paths,
        };
        if paths.is_empty() || paths.iter().any(|path| path.contains("${")) {
            return None;
        }
        let mut set = GlobSetBuilder::new();
        for path in &paths {
            let path = path.trim_start_matches("./").trim_end_matches('/');
            if matches!(path, "" | ".") {
                return None;
            }
            for pattern in [path.to_owned(), format!("{path}/**")] {
                _ = set.add(
                    GlobBuilder::new(&pattern)
                        .literal_separator(true)
                        .build()
                        .ok()?,
                );
            }
        }
        set.build().ok()
    }
}

fn included(root: &Path) -> Option<GlobSet> {
    let text = crate::engine::read_text(root.join(".swiftlint.yml")).ok()?;
    serde_yaml_ng::from_str::<Scope>(&text)
        .ok()?
        .included?
        .matcher()
}

fn in_scope(root: &Path, files: &[PathBuf]) -> Vec<PathBuf> {
    let included = included(root);
    files
        .iter()
        .filter(|file| {
            included
                .as_ref()
                .is_none_or(|set| set.is_match(crate::engine::relative(root, file)))
        })
        .cloned()
        .collect()
}

fn nothing_to_lint(output: &Output) -> bool {
    output.stdout.is_empty()
        && String::from_utf8_lossy(&output.stderr).contains("No lintable files found")
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Result<usize> {
    let before: Vec<_> = files.iter().map(|f| std::fs::read(f).ok()).collect();
    for chunk in in_scope(root, files).chunks(256) {
        let rels: Vec<String> = chunk
            .iter()
            .map(|file| crate::engine::relative(root, file))
            .collect();
        fix_files(root, &rels)?;
    }
    Ok(files
        .iter()
        .zip(before)
        .filter(|(file, old)| std::fs::read(file).ok() != *old)
        .count())
}

fn fix_files(root: &Path, rels: &[String]) -> Result<()> {
    let mut args = vec![
        "--fix".to_owned(),
        "--quiet".to_owned(),
        "--force-exclude".to_owned(),
    ];
    args.extend_from_slice(rels);
    let output = run_tool(
        &SWIFTLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(rels.len()),
    )?;
    if crashed(&output) {
        if rels.len() > 1 {
            let (first, second) = rels.split_at(rels.len().div_ceil(2));
            fix_files(root, first)?;
            fix_files(root, second)?;
        }
        return Ok(());
    }
    if output.status.code().is_none_or(|code| code > 2) {
        bail!("swiftlint --fix failed: {}", failure(&output.stderr));
    }
    Ok(())
}

fn crashed(output: &Output) -> bool {
    output
        .status
        .code()
        .is_none_or(|code| !(0..=255).contains(&code))
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Linted> {
    super::lint_batches(SWIFTLINT.name, root, &in_scope(root, files), |rels| {
        check(root, rels, None)
    })
}

pub(crate) fn lint_with(root: &Path, files: &[PathBuf], config: &Path) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let rels: Vec<String> = chunk
            .iter()
            .map(|file| crate::engine::relative(root, file))
            .collect();
        found.extend(check(root, &rels, Some(config))?);
    }
    Ok(found)
}

fn crash(mut output: Output) -> String {
    output.stderr = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| !line.starts_with("warning: "))
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes();
    super::reason(&output)
}

fn check(root: &Path, rels: &[String], config: Option<&Path>) -> Result<Vec<Found>> {
    let mut args = vec![
        "lint".to_owned(),
        "--reporter".to_owned(),
        "json".to_owned(),
        "--quiet".to_owned(),
    ];
    if let Some(config) = config {
        args.push("--config".to_owned());
        args.push(config.display().to_string());
    } else {
        args.push("--force-exclude".to_owned());
    }
    args.extend_from_slice(rels);
    let output = run_tool(
        &SWIFTLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(rels.len()),
    )?;
    if crashed(&output) {
        return Err(Crashed(crash(output)).into());
    }
    if nothing_to_lint(&output) {
        return Ok(Vec::new());
    }
    if output.stdout.is_empty() && !output.status.success() {
        bail!("swiftlint failed: {}", failure(&output.stderr));
    }
    findings(root, &output.stdout)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::findings;

    const WHITESPACE_ONLY_AND_TODO: &str = r#"[
  {"character": null, "file": "blank.swift", "line": 1, "reason": "Files should not contain leading whitespace", "rule_id": "leading_whitespace", "severity": "Warning", "type": "Leading Whitespace"},
  {"character": null, "file": "blank.swift", "line": null, "reason": "Limit vertical whitespace to a single empty line; currently 2", "rule_id": "vertical_whitespace", "severity": "Warning", "type": "Vertical Whitespace"},
  {"character": 4, "file": "a.swift", "line": 1, "reason": "TODOs should be resolved (a)", "rule_id": "todo", "severity": "Warning", "type": "Todo"}
]"#;

    #[test]
    fn a_violation_without_a_line_is_file_level_and_keeps_the_rest() {
        let found = findings(Path::new("."), WHITESPACE_ONLY_AND_TODO.as_bytes()).unwrap();
        let shown: Vec<(&str, usize, usize, &str)> = found
            .iter()
            .map(|f| (f.path.as_str(), f.line, f.column, f.rule.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("blank.swift", 1, 1, "swiftlint/leading_whitespace"),
                ("blank.swift", 1, 1, "swiftlint/vertical_whitespace"),
                ("a.swift", 1, 4, "swiftlint/todo"),
            ]
        );
    }

    #[test]
    fn an_absolute_path_with_forward_slashes_is_relative_to_the_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("blank.swift"), "   \n\n").unwrap();
        let file = dunce::canonicalize(dir.path())
            .unwrap()
            .join("blank.swift")
            .to_string_lossy()
            .replace('\\', "/");
        let json = serde_json::json!([{
            "character": null,
            "file": file,
            "line": null,
            "reason": "Limit vertical whitespace to a single empty line; currently 2",
            "rule_id": "vertical_whitespace",
            "severity": "Warning",
        }])
        .to_string();
        let found = findings(dir.path(), json.as_bytes()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].path.as_str(), found[0].line), ("blank.swift", 1));
    }
}
