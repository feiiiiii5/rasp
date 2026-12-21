use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use serde_json::{Map, Value};

use super::merge::Effective;
use crate::config::Config;
use crate::diagnostic::{Diagnostic, Severity};

pub(crate) fn ignored(effective: &Effective, project: &Config) -> Vec<String> {
    let mut ignored = effective.ignore_patterns.clone();
    for pattern in &project.files.exclude {
        if !ignored.contains(pattern) {
            ignored.push(pattern.clone());
        }
    }
    ignored
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Ran,
    Skipped,
    Unavailable,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct EngineRun {
    pub(crate) name: &'static str,
    pub(crate) version: Option<String>,
    pub(crate) ran: bool,
    pub(crate) status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
}

impl EngineRun {
    const fn ran(name: &'static str, version: Option<String>) -> Self {
        Self {
            name,
            version,
            ran: true,
            status: Status::Ran,
            reason: None,
        }
    }

    fn not_run(name: &'static str, status: Status, reason: impl Into<String>) -> Self {
        Self {
            name,
            version: None,
            ran: false,
            status,
            reason: Some(reason.into()),
        }
    }

    fn skipped(name: &'static str, reason: impl Into<String>) -> Self {
        Self::not_run(name, Status::Skipped, reason)
    }

    fn failed(name: &'static str, error: &anyhow::Error) -> Self {
        Self::not_run(name, Status::Failed, format!("{error:#}"))
    }

    pub(crate) fn unavailable(name: &'static str) -> Self {
        Self::not_run(
            name,
            Status::Unavailable,
            format!(
                "unavailable on this platform: no {name} build for {}",
                crate::tools::managed::target()
            ),
        )
    }
}

#[derive(Debug, Default)]
pub(crate) struct Files {
    pub(crate) all: Vec<PathBuf>,
    python: Vec<PathBuf>,
    swift: Vec<PathBuf>,
    scripts: usize,
    ignored: Vec<String>,
}

impl Files {
    pub(crate) fn collect(root: &Path, paths: &[PathBuf], patterns: Vec<String>) -> Result<Self> {
        let ignored = crate::config::globset(&patterns)?;
        let mut files = Self {
            ignored: patterns,
            ..Self::default()
        };
        let mut all: Vec<PathBuf> = crate::engine::walk(paths, false)
            .into_iter()
            .filter(|entry| !entry.is_dir)
            .map(|entry| entry.path)
            .filter(|path| !ignored.is_match(crate::engine::relative(root, path)))
            .collect();
        all.retain(|path| {
            let large = std::fs::metadata(path)
                .is_ok_and(|meta| crate::skipped::too_large(path, meta.len()));
            if large {
                files
                    .ignored
                    .push(globset::escape(&crate::engine::relative(root, path)));
            }
            !large
        });
        all.sort();
        for path in &all {
            match path.extension().and_then(|ext| ext.to_str()) {
                Some("py" | "pyi") => files.python.push(path.clone()),
                Some("swift") => files.swift.push(path.clone()),
                _ if crate::oxlint::is_lintable(path) => files.scripts += 1,
                _ => {}
            }
        }
        files.all = all;
        Ok(files)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Collected {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) engines: Vec<EngineRun>,
}

impl Collected {
    fn record(
        &mut self,
        name: &'static str,
        version: Option<String>,
        result: Result<Vec<Diagnostic>>,
    ) {
        match result {
            Ok(found) => {
                self.diagnostics.extend(found);
                self.engines.push(EngineRun::ran(name, version));
            }
            Err(error) => self.engines.push(EngineRun::failed(name, &error)),
        }
    }
}

pub(crate) fn run(
    root: &Path,
    paths: &[PathBuf],
    files: &Files,
    effective: &Effective,
) -> Collected {
    let mut collected = Collected::default();
    collected.record(
        "rasp",
        Some(env!("CARGO_PKG_VERSION").to_owned()),
        native(root, paths, effective, files),
    );
    match &effective.oxlint {
        Some(_) if files.scripts == 0 => collected.engines.push(EngineRun::skipped(
            "oxlint",
            "no JavaScript or TypeScript files",
        )),
        Some(config) => {
            collected.record("oxlint", None, oxlint(root, paths, &files.ignored, config));
        }
        None => {}
    }
    match &effective.ruff {
        Some(_) if files.python.is_empty() => collected
            .engines
            .push(EngineRun::skipped("ruff", "no Python files")),
        Some(_) => collected.record("ruff", None, ruff(root, &files.python, effective)),
        None => {}
    }
    match &effective.swiftlint {
        Some(_) if files.swift.is_empty() => collected
            .engines
            .push(EngineRun::skipped("swiftlint", "no Swift files")),
        Some(_) if !crate::tools::swift::SWIFTLINT.native() => {
            collected.engines.push(EngineRun::unavailable("swiftlint"));
        }
        Some(config) => collected.record(
            "swiftlint",
            Some(crate::tools::swift::SWIFTLINT.version.to_owned()),
            swiftlint(root, &files.swift, config),
        ),
        None => {}
    }
    collected
}

fn to_toml(value: &Value) -> Result<toml::Value> {
    toml::Value::try_from(value).context("a pack setting cannot be expressed in TOML")
}

fn native(
    root: &Path,
    paths: &[PathBuf],
    effective: &Effective,
    files: &Files,
) -> Result<Vec<Diagnostic>> {
    let mut rules = toml::Table::new();
    for (rule, setting) in &effective.native {
        drop(rules.insert(rule.clone(), to_toml(setting)?));
    }
    let mut custom = Vec::new();
    for rule in &effective.custom {
        let mut table = toml::Table::new();
        drop(table.insert("id".to_owned(), rule.id.clone().into()));
        drop(table.insert("pattern".to_owned(), rule.pattern.clone().into()));
        drop(table.insert("message".to_owned(), rule.message.clone().into()));
        drop(table.insert(
            "files".to_owned(),
            toml::Value::Array(rule.files.iter().cloned().map(Into::into).collect()),
        ));
        drop(
            table.insert(
                "level".to_owned(),
                match rule.level.unwrap_or(Severity::Error) {
                    Severity::Off => "off",
                    Severity::Warn => "warn",
                    Severity::Error => "error",
                }
                .into(),
            ),
        );
        if let Some(replace) = &rule.replace {
            drop(table.insert("replace".to_owned(), replace.clone().into()));
        }
        custom.push(toml::Value::Table(table));
    }
    let exclude = files.ignored.iter().cloned().map(Into::into).collect();
    let mut walk = toml::Table::new();
    drop(walk.insert("exclude".to_owned(), toml::Value::Array(exclude)));
    let mut overrides = Vec::new();
    for entry in &effective.native_overrides {
        let mut rules = toml::Table::new();
        for (rule, setting) in &entry.rules {
            drop(rules.insert(rule.clone(), to_toml(setting)?));
        }
        let mut table = toml::Table::new();
        drop(table.insert(
            "files".to_owned(),
            toml::Value::Array(entry.files.iter().cloned().map(Into::into).collect()),
        ));
        drop(table.insert("rules".to_owned(), toml::Value::Table(rules)));
        overrides.push(toml::Value::Table(table));
    }
    let mut table = toml::Table::new();
    drop(table.insert("preset".to_owned(), "none".into()));
    drop(table.insert("rules".to_owned(), toml::Value::Table(rules)));
    drop(table.insert("custom".to_owned(), toml::Value::Array(custom)));
    drop(table.insert("files".to_owned(), toml::Value::Table(walk)));
    drop(table.insert("overrides".to_owned(), toml::Value::Array(overrides)));
    let config: Config = toml::Value::Table(table)
        .try_into()
        .context("the packs' native rules are not valid rasp rules")?;
    let outcome = crate::engine::run(
        &crate::engine::Request {
            root,
            config: &config,
            paths: paths.to_vec(),
            only: None,
            fix: false,
            rule_filter: Vec::new(),
        },
        &|_| {},
    )?;
    Ok(outcome
        .diagnostics
        .into_iter()
        .map(|mut diagnostic| {
            if let Some(id) = diagnostic.rule.strip_prefix("custom/")
                && effective.custom.iter().any(|rule| rule.id == id)
            {
                diagnostic.rule = id.to_owned();
            }
            diagnostic.source = Some("rasp".to_owned());
            diagnostic
        })
        .collect())
}

pub(crate) fn rule_id(raw: &str) -> String {
    let rule = raw.strip_prefix("oxlint/").unwrap_or(raw);
    let (plugin, name) = rule.split_once('/').unwrap_or(("eslint", rule));
    let plugin = match plugin {
        "typescript-eslint" => "typescript",
        "next" => "nextjs",
        other => other,
    };
    format!("{plugin}/{name}")
}

fn oxlint(
    root: &Path,
    paths: &[PathBuf],
    ignored: &[String],
    config: &Map<String, Value>,
) -> Result<Vec<Diagnostic>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("oxlintrc.json");
    std::fs::write(&file, serde_json::to_vec(config)?)?;
    let mut args: Vec<OsString> = vec![
        "-c".into(),
        file.into_os_string(),
        "--disable-nested-config".into(),
        "--format".into(),
        "json".into(),
    ];
    for pattern in ignored {
        args.push("--ignore-pattern".into());
        args.push(pattern.into());
    }
    for path in paths {
        let relative = crate::engine::relative(root, path);
        args.push(if relative.is_empty() {
            ".".into()
        } else {
            relative.into()
        });
    }
    let stdout = crate::oxlint::capture(root, &args)?;
    let text = String::from_utf8(stdout).context("oxlint printed invalid UTF-8")?;
    let (found, _) = crate::pipeline::parse_lint(&text, root, root)
        .context("oxlint printed output rasp cannot read")?;
    Ok(found
        .into_iter()
        .map(|mut diagnostic| {
            diagnostic.rule = rule_id(&diagnostic.rule);
            diagnostic.message = diagnostic.message.replacen(".: ", ". ", 1);
            diagnostic.source = Some("oxlint".to_owned());
            diagnostic
        })
        .collect())
}

fn ruff_config(effective: &Effective) -> Result<String> {
    let Some(ruff) = &effective.ruff else {
        return Ok(String::new());
    };
    let mut table = match to_toml(&Value::Object(ruff.settings.clone()))? {
        toml::Value::Table(table) => table,
        _ => toml::Table::new(),
    };
    let mut lint = match table.remove("lint") {
        Some(toml::Value::Table(lint)) => lint,
        _ => toml::Table::new(),
    };
    let codes =
        |codes: &[String]| toml::Value::Array(codes.iter().cloned().map(Into::into).collect());
    drop(lint.insert("select".to_owned(), codes(&ruff.select)));
    drop(lint.insert("ignore".to_owned(), codes(&ruff.ignore)));
    drop(table.insert("lint".to_owned(), toml::Value::Table(lint)));
    Ok(toml::to_string(&table)?)
}

fn ruff(root: &Path, files: &[PathBuf], effective: &Effective) -> Result<Vec<Diagnostic>> {
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("ruff.toml");
    std::fs::write(&config, ruff_config(effective)?)?;
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let output = crate::child::rasp()?
            .arg("lint")
            .arg("--config")
            .arg(&config)
            .args(["--output-format", "json", "--exit-zero", "--no-cache"])
            .args(chunk.iter().map(|path| crate::engine::relative(root, path)))
            .current_dir(root)
            .stdin(std::process::Stdio::null())
            .output()?;
        if !output.status.success() {
            bail!(
                "ruff failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let (diagnostics, _) = crate::pipeline::parse_lint(&text, root, root)
            .context("ruff printed output rasp cannot read")?;
        found.extend(diagnostics.into_iter().map(|mut diagnostic| {
            let code = diagnostic.rule.trim_start_matches("ruff/");
            diagnostic.severity = effective.ruff_level(code);
            diagnostic.source = Some("ruff".to_owned());
            diagnostic
        }));
    }
    Ok(found)
}

fn swiftlint_yaml(config: &Map<String, Value>) -> Result<String> {
    let mut flat = config.clone();
    if let Some(Value::Object(rules)) = flat.remove("rules") {
        flat.extend(rules);
    }
    Ok(serde_yaml_ng::to_string(&flat)?)
}

fn swiftlint(
    root: &Path,
    files: &[PathBuf],
    config: &Map<String, Value>,
) -> Result<Vec<Diagnostic>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("swiftlint.yml");
    std::fs::write(&file, swiftlint_yaml(config)?)?;
    Ok(crate::tools::swift::lint_with(root, files, Some(&file))?
        .into_iter()
        .map(|found| Diagnostic {
            rule: found.rule,
            severity: found.severity,
            path: found.path,
            line: found.line,
            column: found.column,
            end_line: found.end_line,
            end_column: found.end_column,
            message: found.message,
            source: Some("swiftlint".to_owned()),
            fixable: false,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oxlint_codes_map_to_pack_rule_ids() {
        assert_eq!(
            rule_id("oxlint/typescript-eslint/no-explicit-any"),
            "typescript/no-explicit-any"
        );
        assert_eq!(
            rule_id("oxlint/next/no-img-element"),
            "nextjs/no-img-element"
        );
        assert_eq!(
            rule_id("oxlint/react-hooks/exhaustive-deps"),
            "react-hooks/exhaustive-deps"
        );
        assert_eq!(rule_id("oxlint/eslint/no-debugger"), "eslint/no-debugger");
    }

    #[test]
    fn swiftlint_rule_settings_move_to_the_top_level() {
        let config: Map<String, Value> = serde_json::from_str(
            r#"{"opt_in_rules":["force_unwrapping"],"rules":{"force_cast":{"severity":"error"}}}"#,
        )
        .unwrap();
        let yaml = swiftlint_yaml(&config).unwrap();
        assert!(yaml.contains("force_cast:\n  severity: error"), "{yaml}");
        assert!(!yaml.contains("rules:\n  force_cast"), "{yaml}");
    }
}
