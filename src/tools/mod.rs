mod actions;
mod cfamily;
mod dart;
mod docker;
mod golang;
mod java;
mod kotlin;
mod links;
pub(crate) mod managed;
mod php;
mod proto;
mod ruby;
mod rust;
pub(crate) mod shell;
#[cfg(feature = "sql")]
mod sql;
mod swift;
mod terraform;

pub(crate) use self::cfamily::CppLint;
pub(crate) use self::golang::GoFormat;
pub(crate) use self::java::{JavaFormat, JavaLint};
pub(crate) use self::links::LinksLint;
pub(crate) use self::shell::ShellFormat;
pub(crate) use self::terraform::TerraformLint;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output, Stdio};
use std::time::Instant;

use anyhow::{Context as _, Result};

use crate::config::{Config, FmtConfig};
use crate::diagnostic::{Diagnostic, Fix, LineIndex, Severity};
use crate::engine::{self, Outcome, Plan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Formatter {
    Shfmt,
    Gofmt,
    SwiftFormat,
    Ktlint,
    Dart,
    Terraform,
    Rustfmt,
    ClangFormat,
    GoogleJavaFormat,
    Buf,
    Mago,
    Rubocop,
    #[cfg(feature = "sql")]
    Sqruff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Linter {
    Shellcheck,
    Hadolint,
    Actionlint,
    Govet,
    Swiftlint,
    Ktlint,
    Dart,
    Clippy,
    Buf,
    Mago,
    Rubocop,
    Lychee,
    ClangTidy,
    Java,
    Tflint,
    #[cfg(feature = "sql")]
    Sqruff,
}

#[derive(Debug)]
pub(crate) struct Found {
    pub(crate) rule: String,
    pub(crate) severity: Severity,
    pub(crate) path: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) end_line: usize,
    pub(crate) end_column: usize,
    pub(crate) message: String,
    pub(crate) fixes: Vec<Fix>,
}

pub(crate) fn run_tool(
    tool: &'static managed::Tool,
    args: &[String],
    stdin: Option<&str>,
    cwd: Option<&Path>,
) -> Result<Output> {
    let binary = tool.binary()?;
    let mut command = Command::new(&binary);
    _ = command
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd.filter(|dir| !dir.as_os_str().is_empty()) {
        _ = command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot run {}", binary.display()))?;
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

pub(crate) fn formatter(name: &str) -> Option<Formatter> {
    #[cfg(feature = "sql")]
    if sql::is_sql(name) {
        return Some(Formatter::Sqruff);
    }
    if golang::is_go(name) {
        return Some(Formatter::Gofmt);
    }
    if terraform::is_terraform(name) {
        return Some(Formatter::Terraform);
    }
    if cfamily::is_c_family(name) {
        return Some(Formatter::ClangFormat);
    }
    if java::is_java(name) {
        return Some(Formatter::GoogleJavaFormat);
    }
    if proto::is_proto(name) {
        return Some(Formatter::Buf);
    }
    if php::is_php(name) {
        return Some(Formatter::Mago);
    }
    if ruby::is_ruby(name) && ruby::available() {
        return Some(Formatter::Rubocop);
    }
    if rust::is_rust(name) && rust::can_format() {
        return Some(Formatter::Rustfmt);
    }
    if dart::is_dart(name) && dart::available() {
        return Some(Formatter::Dart);
    }
    if kotlin::is_kotlin(name) && kotlin::available() {
        return Some(Formatter::Ktlint);
    }
    if swift::is_swift(name) && swift::can_format() {
        return Some(Formatter::SwiftFormat);
    }
    shell::is_shell(name).then_some(Formatter::Shfmt)
}

pub(crate) fn format(
    formatter: Formatter,
    path: &Path,
    text: &str,
    config: &FmtConfig,
) -> Result<String> {
    match formatter {
        Formatter::Shfmt => shell::format(path, text, &config.shell),
        Formatter::Gofmt => golang::format(path, text, &config.go),
        Formatter::SwiftFormat => swift::format(path, text),
        Formatter::Ktlint => kotlin::format(path, text),
        Formatter::Dart => dart::format(path, text),
        Formatter::Terraform => terraform::format(path, text),
        Formatter::Rustfmt => rust::format(path, text),
        Formatter::ClangFormat => cfamily::format(path, text),
        Formatter::GoogleJavaFormat => java::format(path, text, &config.java),
        Formatter::Buf => proto::format(path, text),
        Formatter::Mago => php::format(path, text),
        Formatter::Rubocop => ruby::format(path, text),
        #[cfg(feature = "sql")]
        Formatter::Sqruff => sql::format(path, text),
    }
}

pub(crate) fn linter(path: &Path) -> Option<Linter> {
    if actions::is_workflow(path) {
        return Some(Linter::Actionlint);
    }
    let name = path.file_name()?.to_str()?;
    if shell::is_shell(name) {
        return Some(Linter::Shellcheck);
    }
    if golang::is_go(name) || golang::is_go_mod(name) {
        return Some(Linter::Govet);
    }
    if swift::is_swift(name) {
        return Some(Linter::Swiftlint);
    }
    if kotlin::is_kotlin(name) {
        return Some(Linter::Ktlint);
    }
    if dart::is_dart(name) {
        return Some(Linter::Dart);
    }
    if rust::is_rust(name) {
        return Some(Linter::Clippy);
    }
    if proto::is_proto(name) {
        return Some(Linter::Buf);
    }
    if php::is_php(name) {
        return Some(Linter::Mago);
    }
    if ruby::is_ruby(name) {
        return Some(Linter::Rubocop);
    }
    if links::is_markdown(name) {
        return Some(Linter::Lychee);
    }
    if cfamily::is_c_family(name) {
        return Some(Linter::ClangTidy);
    }
    if java::is_java(name) {
        return Some(Linter::Java);
    }
    if terraform::is_terraform(name) {
        return Some(Linter::Tflint);
    }
    #[cfg(feature = "sql")]
    if sql::is_sql(name) {
        return Some(Linter::Sqruff);
    }
    docker::is_dockerfile(name).then_some(Linter::Hadolint)
}

fn configured(config: &Config, rule: &str) -> bool {
    let family = rule.split_once('/').map_or(rule, |(family, _)| family);
    let keys = [rule, family];
    keys.iter().any(|key| config.rules.contains_key(*key))
        || config
            .overrides
            .iter()
            .any(|o| keys.iter().any(|key| o.rules.contains_key(*key)))
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LintOptions {
    pub(crate) fix: bool,
    pub(crate) online: bool,
}

fn collect(
    root: &Path,
    config: &Config,
    files: &[PathBuf],
    options: LintOptions,
    failures: &mut Vec<anyhow::Error>,
) -> Vec<Found> {
    let mut by_linter: BTreeMap<Linter, Vec<PathBuf>> = BTreeMap::new();
    for file in files {
        if let Some(linter) = linter(file) {
            by_linter.entry(linter).or_default().push(file.clone());
        }
    }
    let mut found = Vec::new();
    for (linter, files) in by_linter {
        let result = match linter {
            Linter::Shellcheck => shell::lint(root, &files),
            Linter::Hadolint => docker::lint(root, &files),
            Linter::Actionlint => actions::lint(root, &files),
            Linter::Govet => golang::lint(root, &files),
            Linter::Swiftlint => swift::lint(root, &files),
            Linter::Ktlint => kotlin::lint(root, &files),
            Linter::Dart => dart::lint(root, &files),
            Linter::Clippy => rust::lint(root, &files),
            Linter::Buf => proto::lint(root, &files),
            Linter::Mago => php::lint(root, &files),
            Linter::Rubocop => ruby::lint(root, &files),
            Linter::Lychee => links::lint(root, &files, &config.lint.links, options.online),
            Linter::ClangTidy => cfamily::lint(root, &files, &config.lint.cpp),
            Linter::Java => java::lint(root, &files, &config.lint.java),
            Linter::Tflint => terraform::lint(root, &files, &config.lint.terraform),
            #[cfg(feature = "sql")]
            Linter::Sqruff => sql::lint(root, &files),
        };
        match result {
            Ok(items) => found.extend(items),
            Err(error) => failures.push(error),
        }
    }
    found
}

type Fixer = fn(&Path, &[PathBuf]) -> Result<usize>;

struct Requirement {
    name: &'static str,
    install: &'static str,
    available: fn() -> bool,
}

const JAVA: Requirement = Requirement {
    name: "Java",
    install: "install a JDK or set JAVA_HOME or RASP_JAVA",
    available: kotlin::available,
};

const DART: Requirement = Requirement {
    name: "the Dart SDK",
    install: "install it or set RASP_DART",
    available: dart::available,
};

const RUBOCOP: Requirement = Requirement {
    name: "RuboCop",
    install: "run `gem install rubocop`",
    available: ruby::available,
};

const fn requirement(linter: Linter) -> Option<(&'static Requirement, &'static str)> {
    match linter {
        Linter::Ktlint => Some((&JAVA, "Kotlin")),
        Linter::Java => Some((&JAVA, "Java")),
        Linter::Dart => Some((&DART, "Dart")),
        Linter::Rubocop => Some((&RUBOCOP, "Ruby")),
        _ => None,
    }
}

fn missing_runtimes(files: &[PathBuf]) -> Vec<String> {
    let mut skipped: BTreeMap<&'static str, (&'static str, BTreeSet<&'static str>)> =
        BTreeMap::new();
    for engine in files.iter().filter_map(|file| linter(file)) {
        if let Some((needed, language)) = requirement(engine)
            && !(needed.available)()
        {
            skipped
                .entry(needed.name)
                .or_insert_with(|| (needed.install, BTreeSet::new()))
                .1
                .extend([language]);
        }
    }
    skipped
        .into_iter()
        .map(|(name, (install, languages))| {
            let languages: Vec<&str> = languages.into_iter().collect();
            format!(
                "{name} is not installed, so {} files were not linted; {install}",
                languages.join(" and ")
            )
        })
        .collect()
}

pub(crate) fn lint(
    root: &Path,
    config: &Config,
    files: &[PathBuf],
    options: LintOptions,
) -> Result<(Outcome, Vec<anyhow::Error>, Vec<String>)> {
    let fix = options.fix;
    let started = Instant::now();
    let plan = Plan::new(config, &[])?;
    let mut outcome = Outcome::default();
    #[cfg(feature = "sql")]
    if fix {
        let queries: Vec<PathBuf> = files
            .iter()
            .filter(|file| linter(file) == Some(Linter::Sqruff))
            .cloned()
            .collect();
        outcome.files_fixed += sql::fix(root, &queries)?;
    }
    if fix {
        let fixers: [(Linter, Fixer); 6] = [
            (Linter::Swiftlint, swift::fix),
            (Linter::Ktlint, kotlin::fix),
            (Linter::Dart, dart::fix),
            (Linter::Clippy, rust::fix),
            (Linter::Mago, php::fix),
            (Linter::Rubocop, ruby::fix),
        ];
        for (fixer, run) in fixers {
            let sources: Vec<PathBuf> = files
                .iter()
                .filter(|file| linter(file) == Some(fixer))
                .cloned()
                .collect();
            if !sources.is_empty() {
                outcome.files_fixed += run(root, &sources)?;
            }
        }
    }
    let mut failures = Vec::new();
    let mut found = collect(root, config, files, options, &mut failures);
    if fix {
        let mut edits: BTreeMap<String, Vec<Fix>> = BTreeMap::new();
        for item in &mut found {
            edits
                .entry(item.path.clone())
                .or_default()
                .append(&mut item.fixes);
        }
        for (path, fixes) in edits.into_iter().filter(|(_, f)| !f.is_empty()) {
            let absolute = root.join(&path);
            let text = std::fs::read_to_string(&absolute)?;
            let count = fixes.len();
            if let Some(updated) = engine::apply_fixes(&text, fixes)
                && updated != text
            {
                std::fs::write(&absolute, updated)?;
                outcome.files_fixed += 1;
                outcome.fixes_applied += count;
            }
        }
        if outcome.files_fixed > 0 {
            failures.clear();
            found = collect(root, config, files, options, &mut failures);
        }
    }
    let mut texts: BTreeMap<String, (String, LineIndex)> = BTreeMap::new();
    for item in found {
        let severity = if configured(config, &item.rule) {
            plan.engine_level(&item.rule, &item.path)
        } else {
            item.severity
        };
        if severity == Severity::Off {
            continue;
        }
        let (text, index) = texts.entry(item.path.clone()).or_insert_with(|| {
            let text = std::fs::read_to_string(root.join(&item.path)).unwrap_or_default();
            let index = LineIndex::new(&text);
            (text, index)
        });
        outcome.diagnostics.push(Diagnostic {
            source: Some(index.line_text(text, item.line).to_owned()),
            rule: item.rule,
            severity,
            path: item.path,
            line: item.line,
            column: item.column,
            end_line: item.end_line,
            end_column: item.end_column,
            message: item.message,
            fixable: !item.fixes.is_empty(),
        });
    }
    engine::sort(&mut outcome.diagnostics);
    outcome.files_checked = files
        .iter()
        .filter_map(|file| linter(file))
        .filter(|engine| requirement(*engine).is_none_or(|(needed, _)| (needed.available)()))
        .count();
    outcome.duration = started.elapsed();
    Ok((outcome, failures, missing_runtimes(files)))
}

#[derive(Debug, Clone, Copy)]
struct Ecosystem {
    name: &'static str,
    tools: &'static [&'static managed::Tool],
}

const ECOSYSTEMS: &[Ecosystem] = &[
    Ecosystem {
        name: "shell",
        tools: &[&shell::SHFMT, &shell::SHELLCHECK],
    },
    Ecosystem {
        name: "dockerfile",
        tools: &[&docker::HADOLINT],
    },
    Ecosystem {
        name: "go",
        tools: &[&golang::GOFMT],
    },
    Ecosystem {
        name: "swift",
        tools: &[&swift::SWIFTLINT],
    },
    Ecosystem {
        name: "kotlin",
        tools: &[&kotlin::KTLINT],
    },
    Ecosystem {
        name: "terraform",
        tools: &[&terraform::TERRAFORM, &terraform::TFLINT],
    },
    Ecosystem {
        name: "c-family",
        tools: &[&cfamily::CLANG_FORMAT, &cfamily::CLANG_TIDY],
    },
    Ecosystem {
        name: "java",
        tools: &[&java::GOOGLE_JAVA_FORMAT, &java::CHECKSTYLE],
    },
    Ecosystem {
        name: "protobuf",
        tools: &[&proto::BUF],
    },
    Ecosystem {
        name: "php",
        tools: &[&php::MAGO],
    },
    Ecosystem {
        name: "markdown",
        tools: &[&links::LYCHEE],
    },
    Ecosystem {
        name: "github-actions",
        tools: &[&actions::ACTIONLINT, &shell::SHELLCHECK],
    },
];

fn ecosystem(path: &Path) -> Option<&'static str> {
    linter(path).map(|linter| match linter {
        Linter::Shellcheck => "shell",
        Linter::Hadolint => "dockerfile",
        Linter::Actionlint => "github-actions",
        Linter::Govet => "go",
        Linter::Swiftlint => "swift",
        Linter::Ktlint => "kotlin",
        Linter::Dart => "dart",
        Linter::Clippy => "rust",
        Linter::Buf => "protobuf",
        Linter::Mago => "php",
        Linter::Rubocop => "ruby",
        Linter::Lychee => "markdown",
        Linter::ClangTidy => "c-family",
        Linter::Java => "java",
        Linter::Tflint => "terraform",
        #[cfg(feature = "sql")]
        Linter::Sqruff => "sql",
    })
}

const TOOLCHAINS: &[(&str, &str)] = &[
    ("go", "go vet and go mod tidy from your Go toolchain"),
    ("swift", "swift-format from your Swift toolchain"),
    ("kotlin", "your Java to run ktlint"),
    ("dart", "dart format and dart analyze from your Dart SDK"),
    ("rust", "rustfmt and cargo clippy from your Rust toolchain"),
    ("ruby", "your RuboCop"),
    ("java", "your Java to run Checkstyle or PMD"),
    ("sql", "sqruff, compiled into rasp"),
];

pub(crate) fn walk(root: &Path) -> impl Iterator<Item = ignore::DirEntry> {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build()
        .filter_map(Result::ok)
}

pub(crate) fn detect(root: &Path) -> Vec<&'static str> {
    let mut found = Vec::new();
    for entry in walk(root) {
        if let Some(name) = ecosystem(entry.path())
            && !found.contains(&name)
        {
            found.push(name);
        }
    }
    found
}

pub(crate) fn init(root: &Path) -> Result<ExitCode> {
    let found = detect(root);
    let mut out = std::io::stdout().lock();
    if found.is_empty() {
        writeln!(
            out,
            "no ecosystem here needs an external tool; run `rasp init --agents` to wire coding agents or `rasp init --ci github` to add a CI workflow"
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    for (name, uses) in TOOLCHAINS.iter().filter(|(name, _)| found.contains(name)) {
        writeln!(out, "{name}: uses {uses}")?;
    }
    for eco in ECOSYSTEMS.iter().filter(|eco| found.contains(&eco.name)) {
        for tool in eco.tools.iter().filter(|tool| tool.native()) {
            let path = tool.binary()?;
            writeln!(
                out,
                "{}: {} {} at {}",
                eco.name,
                tool.name,
                tool.version,
                path.display()
            )?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::detect;

    #[test]
    fn detects_every_ecosystem() {
        let dir = tempfile::tempdir().unwrap();
        let files = [
            ("deploy.sh", "shell"),
            ("Dockerfile", "dockerfile"),
            (".github/workflows/ci.yml", "github-actions"),
            ("main.go", "go"),
            ("App.swift", "swift"),
            ("App.kt", "kotlin"),
            ("lib/main.dart", "dart"),
            ("src/lib.rs", "rust"),
            ("api.proto", "protobuf"),
            ("index.php", "php"),
            ("Gemfile", "ruby"),
            ("README.md", "markdown"),
            ("main.tf", "terraform"),
            ("src/vec.cpp", "c-family"),
            ("App.java", "java"),
        ];
        for (rel, _) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let found = detect(dir.path());
        for (rel, ecosystem) in files {
            assert!(
                found.contains(&ecosystem),
                "{rel} is {ecosystem}: {found:?}"
            );
        }
    }
}
