use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::tool_key::Key;
use super::{Found, run_tool};
#[derive(Debug, Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Runtime {
    Native,
    Jvm,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Style {
    #[default]
    Google,
    Aosp,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is one google-java-format switch read from rasp.toml"
)]
pub(crate) struct JavaFormat {
    runtime: Option<Runtime>,
    style: Style,
    sort_imports: bool,
    remove_unused_imports: bool,
    reflow_long_strings: bool,
    format_javadoc: bool,
}

impl Default for JavaFormat {
    fn default() -> Self {
        Self {
            runtime: None,
            style: Style::Google,
            sort_imports: true,
            remove_unused_imports: true,
            reflow_long_strings: true,
            format_javadoc: true,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct JavaLint {
    #[serde(default)]
    engine: Engine,
    config: Option<String>,
}
use crate::diagnostic::Severity;

pub(crate) static GOOGLE_JAVA_FORMAT: Tool = Tool {
    name: "google-java-format",
    version: "2.0.0",
    env: "RASP_GOOGLE_JAVA_FORMAT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_linux-x86-64",
            sha256: "c351f587e6dd1f11836be7296894ea2ab3bd91847dbd14101f4f04d390380fe9",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_linux-arm64",
            sha256: "3193ae2e3a32634a45effc9f575005e7adf202699ab4d9d6488ff1a715588d10",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_darwin-arm64",
            sha256: "04b13ad486bcc29ef64f7168c2d3eb330e73ae458610ba5bcf44f6018b655dc4",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_windows-x86-64.exe",
            sha256: "6e757021d3b5a8133ca3b5b1915c4cf38dc46ad0886bc9059fcc2ccb7b6036e5",
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) static GOOGLE_JAVA_FORMAT_JAR: Tool = Tool {
    name: "google-java-format-jar",
    version: "2.0.0",
    env: "RASP_GOOGLE_JAVA_FORMAT_JAR",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format-2.0.0-all-deps.jar",
            sha256: "c78feb48c549fa7114b7ea11db3b456808f7b371ffe84e6643a44dd2f9588639",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format-2.0.0-all-deps.jar",
            sha256: "c78feb48c549fa7114b7ea11db3b456808f7b371ffe84e6643a44dd2f9588639",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format-2.0.0-all-deps.jar",
            sha256: "c78feb48c549fa7114b7ea11db3b456808f7b371ffe84e6643a44dd2f9588639",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format-2.0.0-all-deps.jar",
            sha256: "c78feb48c549fa7114b7ea11db3b456808f7b371ffe84e6643a44dd2f9588639",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format-2.0.0-all-deps.jar",
            sha256: "c78feb48c549fa7114b7ea11db3b456808f7b371ffe84e6643a44dd2f9588639",
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) static CHECKSTYLE: Tool = Tool {
    name: "checkstyle",
    version: "14.5.0",
    env: "RASP_CHECKSTYLE",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/checkstyle/checkstyle/releases/download/checkstyle-14.5.0/checkstyle-14.5.0-all.jar",
            sha256: "7c0244e749b5265b0ee0c5af17b9eedfe89cb67224b7b25403953d0fa98f2b01",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/checkstyle/checkstyle/releases/download/checkstyle-14.5.0/checkstyle-14.5.0-all.jar",
            sha256: "7c0244e749b5265b0ee0c5af17b9eedfe89cb67224b7b25403953d0fa98f2b01",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/checkstyle/checkstyle/releases/download/checkstyle-14.5.0/checkstyle-14.5.0-all.jar",
            sha256: "7c0244e749b5265b0ee0c5af17b9eedfe89cb67224b7b25403953d0fa98f2b01",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/checkstyle/checkstyle/releases/download/checkstyle-14.5.0/checkstyle-14.5.0-all.jar",
            sha256: "7c0244e749b5265b0ee0c5af17b9eedfe89cb67224b7b25403953d0fa98f2b01",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/checkstyle/checkstyle/releases/download/checkstyle-14.5.0/checkstyle-14.5.0-all.jar",
            sha256: "7c0244e749b5265b0ee0c5af17b9eedfe89cb67224b7b25403953d0fa98f2b01",
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) static PMD: Tool = Tool {
    name: "pmd",
    version: "7.30.0",
    env: "RASP_PMD",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/pmd/pmd/releases/download/pmd_releases%2F7.30.0/pmd-dist-7.30.0-bin.zip",
            sha256: "14fbf34dbcb51e895e27c33898cd6d7e9d028b1cc22ae23a5e8b100f7538446e",
            archive: Archive::ZipTree(&["pmd-bin-7.30.0/lib/", "pmd-bin-7.30.0/LICENSE"]),
            member: "pmd-bin-7.30.0/LICENSE",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/pmd/pmd/releases/download/pmd_releases%2F7.30.0/pmd-dist-7.30.0-bin.zip",
            sha256: "14fbf34dbcb51e895e27c33898cd6d7e9d028b1cc22ae23a5e8b100f7538446e",
            archive: Archive::ZipTree(&["pmd-bin-7.30.0/lib/", "pmd-bin-7.30.0/LICENSE"]),
            member: "pmd-bin-7.30.0/LICENSE",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/pmd/pmd/releases/download/pmd_releases%2F7.30.0/pmd-dist-7.30.0-bin.zip",
            sha256: "14fbf34dbcb51e895e27c33898cd6d7e9d028b1cc22ae23a5e8b100f7538446e",
            archive: Archive::ZipTree(&["pmd-bin-7.30.0/lib/", "pmd-bin-7.30.0/LICENSE"]),
            member: "pmd-bin-7.30.0/LICENSE",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/pmd/pmd/releases/download/pmd_releases%2F7.30.0/pmd-dist-7.30.0-bin.zip",
            sha256: "14fbf34dbcb51e895e27c33898cd6d7e9d028b1cc22ae23a5e8b100f7538446e",
            archive: Archive::ZipTree(&["pmd-bin-7.30.0/lib/", "pmd-bin-7.30.0/LICENSE"]),
            member: "pmd-bin-7.30.0/LICENSE",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/pmd/pmd/releases/download/pmd_releases%2F7.30.0/pmd-dist-7.30.0-bin.zip",
            sha256: "14fbf34dbcb51e895e27c33898cd6d7e9d028b1cc22ae23a5e8b100f7538446e",
            archive: Archive::ZipTree(&["pmd-bin-7.30.0/lib/", "pmd-bin-7.30.0/LICENSE"]),
            member: "pmd-bin-7.30.0/LICENSE",
        },
    ],
};

const JAVAC_EXPORTS: &[&str] = &["api", "code", "file", "parser", "tree", "util"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Engine {
    #[default]
    Checkstyle,
    Pmd,
}

fn run_java(args: &[String], stdin: Option<&str>, dir: &Path) -> Result<Output> {
    let java = super::kotlin::java()
        .context("Java linting and the google-java-format jar need Java; install a JDK or set JAVA_HOME or RASP_JAVA")?;
    let mut child = Command::new(java)
        .args(super::kotlin::JVM_LOGS_TO_STDERR)
        .args(args)
        .current_dir(dir)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {}", java.display()))?;
    let writer = stdin.zip(child.stdin.take()).map(|(text, mut pipe)| {
        let text = text.to_owned();
        std::thread::spawn(move || pipe.write_all(text.as_bytes()))
    });
    let output = child.wait_with_output()?;
    if let Some(writer) = writer {
        drop(writer.join());
    }
    Ok(output)
}

fn format_on_jvm(args: &[String], text: &str, dir: &Path) -> Result<Output> {
    let mut command: Vec<String> = JAVAC_EXPORTS
        .iter()
        .map(|package| {
            format!("--add-exports=jdk.compiler/com.sun.tools.javac.{package}=ALL-UNNAMED")
        })
        .collect();
    command.push("-jar".to_owned());
    command.push(
        GOOGLE_JAVA_FORMAT_JAR
            .binary()?
            .to_string_lossy()
            .into_owned(),
    );
    command.extend(args.iter().cloned());
    run_java(&command, Some(text), dir)
}

pub(crate) fn is_java(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "java")
}

fn format_flags(options: &JavaFormat) -> Vec<String> {
    let flags = [
        (options.style == Style::Aosp, "--aosp"),
        (!options.sort_imports, "--skip-sorting-imports"),
        (
            !options.remove_unused_imports,
            "--skip-removing-unused-imports",
        ),
        (
            !options.reflow_long_strings,
            "--skip-reflowing-long-strings",
        ),
        (!options.format_javadoc, "--skip-javadoc-formatting"),
    ];
    flags
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, flag)| flag.to_owned())
        .collect()
}

fn format_on_jvm_runtime(options: &JavaFormat) -> bool {
    options.runtime.map_or_else(
        || !GOOGLE_JAVA_FORMAT.native(),
        |runtime| matches!(runtime, Runtime::Jvm),
    )
}

pub(crate) fn format_identity(key: &mut Key, options: &JavaFormat) -> Option<()> {
    if format_on_jvm_runtime(options) {
        key.tool(&GOOGLE_JAVA_FORMAT_JAR)?;
        key.binary(super::kotlin::java()?)?;
        key.env(&["JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS"]);
        Some(())
    } else {
        key.tool(&GOOGLE_JAVA_FORMAT)
    }
}

pub(crate) fn format(path: &Path, text: &str, options: &JavaFormat) -> Result<String> {
    let jvm = format_on_jvm_runtime(options);
    let mut args = format_flags(options);
    args.push("-".to_owned());
    let output = if jvm {
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        format_on_jvm(&args, text, dir)?
    } else {
        run_tool(&GOOGLE_JAVA_FORMAT, &args, Some(text), path.parent())?
    };
    if !output.status.success() {
        bail!(
            "{}",
            String::from_utf8_lossy(&output.stderr)
                .trim()
                .replace("<stdin>", &path.display().to_string())
        );
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[derive(Deserialize)]
struct PmdReport {
    #[serde(default)]
    files: Vec<PmdFile>,
    #[serde(default, rename = "processingErrors")]
    processing_errors: Vec<PmdError>,
    #[serde(default, rename = "configurationErrors")]
    configuration_errors: Vec<PmdConfigError>,
}

#[derive(Deserialize)]
struct PmdFile {
    filename: String,
    violations: Vec<PmdViolation>,
}

#[derive(Deserialize)]
struct PmdViolation {
    beginline: usize,
    begincolumn: usize,
    endline: usize,
    endcolumn: usize,
    description: String,
    rule: String,
    priority: u8,
}

#[derive(Deserialize)]
struct PmdError {
    filename: String,
    message: String,
}

#[derive(Deserialize)]
struct PmdConfigError {
    message: String,
}

#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant exercised by the tests"
)]
static CHECKSTYLE_LINE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^\[(WARN|ERROR|INFO)\] (.+?):(\d+):(?:(\d+):)? (.*) \[(\w+)\]$")
        .expect("valid checkstyle pattern")
});

pub(crate) struct Settings {
    pub(crate) engine: Engine,
    pub(crate) config: String,
}

pub(crate) fn settings(root: &Path, options: &JavaLint) -> Settings {
    let engine = options.engine;
    let config = options.config.clone();
    let (candidates, fallback): (&[&str], &str) = match engine {
        Engine::Checkstyle => (
            &["checkstyle.xml", "config/checkstyle/checkstyle.xml"],
            "/google_checks.xml",
        ),
        Engine::Pmd => (
            &["pmd.xml", "pmd-ruleset.xml", "config/pmd/pmd.xml"],
            "rulesets/java/quickstart.xml",
        ),
    };
    let config = config
        .map(|path| root.join(path).to_string_lossy().into_owned())
        .or_else(|| {
            candidates
                .iter()
                .map(|name| root.join(name))
                .find(|path| path.is_file())
                .map(|path| path.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| fallback.to_owned());
    Settings { engine, config }
}

pub(crate) fn lint(root: &Path, files: &[PathBuf], options: &JavaLint) -> Result<Vec<Found>> {
    let settings = settings(root, options);
    if super::kotlin::java().is_none() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let sources: Vec<String> = chunk
            .iter()
            .map(|path| crate::engine::relative(root, path))
            .collect();
        match settings.engine {
            Engine::Checkstyle => checkstyle(root, &sources, &settings.config, &mut found)?,
            Engine::Pmd => pmd(root, &sources, &settings.config, &mut found)?,
        }
    }
    Ok(found)
}

fn checkstyle(root: &Path, sources: &[String], config: &str, found: &mut Vec<Found>) -> Result<()> {
    let mut args = vec![
        "-jar".to_owned(),
        CHECKSTYLE.binary()?.to_string_lossy().into_owned(),
        "-c".to_owned(),
        config.to_owned(),
    ];
    args.extend(sources.iter().cloned());
    let output = run_java(&args, None, root)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut matched = false;
    for line in stdout.lines() {
        let Some(caps) = CHECKSTYLE_LINE.captures(line) else {
            continue;
        };
        matched = true;
        let number = |i: usize| {
            caps.get(i)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(1)
        };
        let (line, column) = (number(3), number(4));
        let file = root.join(caps.get(2).map_or("", |m| m.as_str()));
        found.push(Found {
            rule: format!("checkstyle/{}", caps.get(6).map_or("", |m| m.as_str())),
            severity: if caps.get(1).is_some_and(|m| m.as_str() == "ERROR") {
                Severity::Error
            } else {
                Severity::Warn
            },
            path: crate::engine::relative(root, &file),
            line,
            column,
            end_line: line,
            end_column: column,
            message: caps.get(5).map_or("", |m| m.as_str()).to_owned(),
            fixes: Vec::new(),
        });
    }
    if !matched && !stdout.contains("Audit done.") {
        bail!("checkstyle failed: {}", super::reason(&output));
    }
    Ok(())
}

fn pmd(root: &Path, sources: &[String], ruleset: &str, found: &mut Vec<Found>) -> Result<()> {
    let lib = PMD
        .binary()?
        .parent()
        .context("pmd has no install directory")?
        .join("lib");
    let separator = if cfg!(windows) { ";" } else { ":" };
    let classpath = format!("{}{separator}{}", lib.join("*").display(), lib.display());
    let args = vec![
        "-cp".to_owned(),
        classpath,
        "net.sourceforge.pmd.cli.PmdCli".to_owned(),
        "check".to_owned(),
        "--no-cache".to_owned(),
        "--no-progress".to_owned(),
        "-f".to_owned(),
        "json".to_owned(),
        "-R".to_owned(),
        ruleset.to_owned(),
        "-d".to_owned(),
        sources.join(","),
    ];
    let output = run_java(&args, None, root)?;
    let Ok(report) = serde_json::from_slice::<PmdReport>(&output.stdout) else {
        bail!("pmd failed: {}", super::reason(&output));
    };
    if let Some(error) = report.configuration_errors.first() {
        bail!("pmd configuration error: {}", error.message);
    }
    for file in report.files {
        let path = crate::engine::relative(root, &root.join(&file.filename));
        for violation in file.violations {
            found.push(Found {
                rule: format!("pmd/{}", violation.rule),
                severity: if violation.priority <= 2 {
                    Severity::Error
                } else {
                    Severity::Warn
                },
                path: path.clone(),
                line: violation.beginline,
                column: violation.begincolumn,
                end_line: violation.endline,
                end_column: violation.endcolumn,
                message: violation.description,
                fixes: Vec::new(),
            });
        }
    }
    for error in report.processing_errors {
        let path = crate::engine::relative(root, &root.join(&error.filename));
        found.push(Found {
            rule: "pmd/processing-error".to_owned(),
            severity: Severity::Error,
            path,
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
            message: error.message.lines().next().unwrap_or_default().to_owned(),
            fixes: Vec::new(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{JavaFormat, format_flags};

    #[test]
    fn defaults_keep_every_google_java_format_pass_on() {
        assert_eq!(format_flags(&JavaFormat::default()), Vec::<String>::new());
        let empty: JavaFormat = toml::from_str("").unwrap();
        assert_eq!(format_flags(&empty), Vec::<String>::new());
        let config = crate::config::Config::parse("", std::path::Path::new("rasp.toml")).unwrap();
        assert_eq!(format_flags(&config.fmt.java), Vec::<String>::new());
        let set: JavaFormat = toml::from_str("style = \"aosp\"\nsort_imports = false\n").unwrap();
        assert_eq!(format_flags(&set), ["--aosp", "--skip-sorting-imports"]);
    }
}
