mod dotenv;
mod spec;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use globset::Glob;
use schemars::JsonSchema;
use serde::Deserialize;

use self::dotenv::Entry;
pub(crate) use self::spec::VarSpec;
use crate::diagnostic::{Diagnostic, Severity};
use crate::engine::Outcome;
use crate::output::{self, Format};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct EnvConfig {
    #[serde(default)]
    pub(crate) files: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) example: Option<String>,
    #[serde(default)]
    pub(crate) schema: Option<String>,
    #[serde(default)]
    pub(crate) allow_extra: bool,
    #[serde(default)]
    pub(crate) vars: BTreeMap<String, VarSpec>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum EnvCommand {
    #[command(
        about = "Check .env files against the schema in rasp.toml or .env.schema and keep .env.example in sync, never printing values"
    )]
    Check(CheckArgs),
}

#[derive(Debug, Args)]
pub(crate) struct CheckArgs {
    #[arg(
        help = "Env files to check, defaults to [env].files or .env and .env.* in the project root"
    )]
    files: Vec<PathBuf>,
    #[arg(
        long,
        value_enum,
        help = "Output format, defaults to pretty, or github inside GitHub Actions"
    )]
    format: Option<Format>,
    #[arg(
        long,
        help = "Also check the current process environment against the schema"
    )]
    process: bool,
    #[arg(long, help = "Exit non-zero when warnings are found")]
    deny_warnings: bool,
    #[arg(long, help = "Path to a rasp.toml")]
    config: Option<PathBuf>,
    #[arg(
        long,
        short,
        help = "Print only the problem count; machine formats print in full"
    )]
    quiet: bool,
}

pub(crate) fn command(command: EnvCommand) -> Result<ExitCode> {
    match command {
        EnvCommand::Check(args) => check(&args),
    }
}

const SKIPPED_SUFFIXES: &[&str] = &[
    ".example",
    ".sample",
    ".template",
    ".schema",
    ".dist",
    ".defaults",
];

fn is_env_name(name: &str) -> bool {
    (name == ".env" || name.starts_with(".env."))
        && !SKIPPED_SUFFIXES.iter().any(|s| name.ends_with(s))
}

fn discover(root: &Path, config: &EnvConfig) -> Result<Vec<PathBuf>> {
    let Some(patterns) = &config.files else {
        let mut found: Vec<PathBuf> = std::fs::read_dir(root)?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|t| !t.is_dir()))
            .filter(|entry| is_env_name(&entry.file_name().to_string_lossy()))
            .map(|entry| entry.path())
            .collect();
        found.sort();
        return Ok(found);
    };
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in patterns {
        _ = builder.add(
            Glob::new(pattern.trim_start_matches("./"))
                .with_context(|| format!("bad glob `{pattern}` in [env].files"))?,
        );
    }
    let set = builder.build()?;
    let mut found: Vec<PathBuf> = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .ignore(false)
        .filter_entry(|entry| {
            let name = entry.file_name();
            !(entry.depth() > 0
                && entry.file_type().is_some_and(|t| t.is_dir())
                && (name == ".git"
                    || name == "node_modules"
                    || name == ".rasp"
                    || name == "target"))
        })
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| !t.is_dir()))
        .map(ignore::DirEntry::into_path)
        .filter(|path| {
            path.strip_prefix(root)
                .is_ok_and(|relative| set.is_match(relative.to_string_lossy().replace('\\', "/")))
        })
        .filter(|path| {
            path.file_name().is_some_and(|name| {
                !SKIPPED_SUFFIXES
                    .iter()
                    .any(|s| name.to_string_lossy().ends_with(s))
            })
        })
        .collect();
    found.sort();
    Ok(found)
}

#[derive(Debug)]
struct Reporter<'a> {
    root: &'a Path,
    diagnostics: Vec<Diagnostic>,
}

impl Reporter<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "each finding names its file, line, key, level, rule and message"
    )]
    fn push(
        &mut self,
        path: &Path,
        line: usize,
        key: &str,
        severity: Severity,
        rule: &str,
        message: String,
    ) {
        let display = if path.as_os_str().is_empty() {
            "(process environment)".to_owned()
        } else {
            crate::engine::relative(self.root, path)
        };
        self.diagnostics.push(Diagnostic {
            rule: rule.to_owned(),
            severity,
            path: display,
            line: line.max(1),
            column: 1,
            end_line: line.max(1),
            end_column: key.chars().count() + 1,
            message,
            source: None,
            fixable: false,
        });
    }
}

#[derive(Debug)]
struct Parsed {
    path: PathBuf,
    entries: Vec<Entry>,
}

impl Parsed {
    fn keys(&self) -> BTreeMap<&str, &Entry> {
        let mut keys = BTreeMap::new();
        for entry in &self.entries {
            _ = keys.insert(entry.key.as_str(), entry);
        }
        keys
    }
}

fn load_file(path: &Path, reporter: &mut Reporter<'_>) -> Result<Parsed> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let (entries, errors) = dotenv::parse(&text);
    for error in errors {
        reporter.push(
            path,
            error.line,
            "",
            Severity::Error,
            "env-syntax",
            error.message,
        );
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &entries {
        if let Some(first) = seen.insert(entry.key.clone(), entry.line) {
            reporter.push(
                path,
                entry.line,
                &entry.key,
                Severity::Warn,
                "env-duplicate",
                format!(
                    "{} is set again here; line {first} is overridden",
                    entry.key
                ),
            );
        }
    }
    Ok(Parsed {
        path: path.to_path_buf(),
        entries,
    })
}

fn check_values(
    source: &Path,
    values: &BTreeMap<String, (String, usize)>,
    vars: &BTreeMap<String, VarSpec>,
    allow_extra: bool,
    reporter: &mut Reporter<'_>,
    own: &BTreeSet<String>,
) {
    for (key, (value, line)) in values {
        if !own.contains(key) {
            continue;
        }
        match vars.get(key) {
            Some(spec) => {
                if let Err(problem) = spec.validate(value) {
                    reporter.push(
                        source,
                        *line,
                        key,
                        Severity::Error,
                        "env-type",
                        format!("{key} {problem}"),
                    );
                }
            }
            None if !vars.is_empty() && !allow_extra => reporter.push(
                source,
                *line,
                key,
                Severity::Warn,
                "env-unknown",
                format!("{key} is not declared in the env schema"),
            ),
            None => {}
        }
    }
    for (key, spec) in vars {
        if spec.is_required() && !values.contains_key(key) {
            reporter.push(
                source,
                1,
                "",
                Severity::Error,
                "env-missing",
                format!("{key} is required but not set"),
            );
        }
    }
}

fn values_of(parsed: &[&Parsed]) -> BTreeMap<String, (String, usize)> {
    let mut values = BTreeMap::new();
    for file in parsed {
        for entry in &file.entries {
            drop(values.insert(entry.key.clone(), (entry.value.clone(), entry.line)));
        }
    }
    values
}

#[expect(
    clippy::too_many_lines,
    reason = "the checks run in one pass over the parsed files"
)]
pub(crate) fn check(args: &CheckArgs) -> Result<ExitCode> {
    let started = Instant::now();
    let cwd = std::env::current_dir()?.canonicalize()?;
    let loaded = crate::config::load(&cwd, args.config.as_deref())?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let config = &loaded.config.env;
    let mut reporter = Reporter {
        root: &root,
        diagnostics: Vec::new(),
    };
    let schema_path = config
        .schema
        .as_ref()
        .map_or_else(|| root.join(".env.schema"), |s| root.join(s));
    let mut vars = BTreeMap::new();
    let mut files_checked = 0;
    if schema_path.is_file() {
        files_checked += 1;
        let text = std::fs::read_to_string(&schema_path)?;
        let (parsed, errors) = spec::parse_schema(&text);
        for error in errors {
            reporter.push(
                &schema_path,
                error.line,
                "",
                Severity::Error,
                "env-schema",
                error.message,
            );
        }
        vars.extend(parsed);
    } else if config.schema.is_some() {
        anyhow::bail!("env schema {} does not exist", schema_path.display());
    }
    for (key, spec) in &config.vars {
        if let Err(problem) = spec.check_definition() {
            anyhow::bail!("[env.vars.{key}] {problem}");
        }
        drop(vars.insert(key.clone(), spec.clone()));
    }
    let files = if args.files.is_empty() {
        discover(&root, config)?
    } else {
        args.files
            .iter()
            .map(|f| {
                cwd.join(f)
                    .canonicalize()
                    .with_context(|| format!("no such file {}", f.display()))
            })
            .collect::<Result<Vec<_>>>()?
    };
    let mut parsed = Vec::new();
    for file in &files {
        files_checked += 1;
        parsed.push(load_file(file, &mut reporter)?);
    }
    let base_path = root.join(".env");
    let base = parsed.iter().find(|p| p.path == base_path);
    let unchecked_base = match base {
        None if base_path.is_file() => Some(load_file(
            &base_path,
            &mut Reporter {
                root: &root,
                diagnostics: Vec::new(),
            },
        )?),
        _ => None,
    };
    for file in &parsed {
        let layered = file
            .path
            .file_name()
            .is_some_and(|name| is_env_name(&name.to_string_lossy()));
        let layers: Vec<&Parsed> =
            match base.or_else(|| unchecked_base.as_ref().filter(|_| layered)) {
                Some(base) if base.path != file.path => vec![base, file],
                _ => vec![file],
            };
        let own: BTreeSet<String> = file.entries.iter().map(|e| e.key.clone()).collect();
        check_values(
            &file.path,
            &values_of(&layers),
            &vars,
            config.allow_extra,
            &mut reporter,
            &own,
        );
    }
    if args.process {
        let values: BTreeMap<String, (String, usize)> = std::env::vars()
            .filter(|(key, _)| vars.contains_key(key))
            .map(|(key, value)| (key, (value, 0)))
            .collect();
        let own: BTreeSet<String> = values.keys().cloned().collect();
        check_values(Path::new(""), &values, &vars, true, &mut reporter, &own);
    }
    let example_path = config
        .example
        .as_ref()
        .map_or_else(|| root.join(".env.example"), |e| root.join(e));
    if example_path.is_file() {
        files_checked += 1;
        let example = load_file(&example_path, &mut reporter)?;
        let documented = example.keys();
        for file in &parsed {
            for entry in &file.entries {
                if !documented.contains_key(entry.key.as_str()) {
                    reporter.push(
                        &file.path,
                        entry.line,
                        &entry.key,
                        Severity::Warn,
                        "env-example-missing",
                        format!(
                            "{} is set here but missing from {}",
                            entry.key,
                            crate::engine::relative(&root, &example_path)
                        ),
                    );
                }
            }
        }
        if let Some(base) = base {
            let set = base.keys();
            for entry in &example.entries {
                if !set.contains_key(entry.key.as_str())
                    && vars
                        .get(&entry.key)
                        .is_none_or(|spec| spec.default.is_none())
                {
                    reporter.push(
                        &example.path,
                        entry.line,
                        &entry.key,
                        Severity::Warn,
                        "env-example-extra",
                        format!("{} is listed here but not set in .env", entry.key),
                    );
                }
            }
        }
        for key in vars.keys() {
            if !documented.contains_key(key.as_str()) {
                reporter.push(
                    &example.path,
                    1,
                    "",
                    Severity::Warn,
                    "env-example-missing",
                    format!("{key} is declared in the env schema but missing from this file"),
                );
            }
        }
        for entry in &example.entries {
            match vars.get(&entry.key) {
                Some(spec)
                    if spec.secret
                        && !entry.value.trim().is_empty()
                        && !dotenv::is_placeholder(&entry.value) =>
                {
                    reporter.push(
                        &example.path,
                        entry.line,
                        &entry.key,
                        Severity::Warn,
                        "env-example-secret",
                        format!(
                            "{} is secret, so leave its example value empty or a placeholder",
                            entry.key
                        ),
                    );
                }
                None if !vars.is_empty() && !config.allow_extra => reporter.push(
                    &example.path,
                    entry.line,
                    &entry.key,
                    Severity::Warn,
                    "env-unknown",
                    format!("{} is not declared in the env schema", entry.key),
                ),
                _ => {}
            }
        }
    }
    let mut diagnostics = reporter.diagnostics;
    diagnostics.sort_by(|a, b| (&a.path, a.line, &a.message).cmp(&(&b.path, b.line, &b.message)));
    let outcome = Outcome {
        diagnostics,
        files_checked,
        duration: started.elapsed(),
        ..Outcome::default()
    };
    finish(&outcome, &root, args.format, args.quiet, args.deny_warnings)
}

pub(crate) fn finish(
    outcome: &Outcome,
    root: &Path,
    format: Option<Format>,
    quiet: bool,
    deny_warnings: bool,
) -> Result<ExitCode> {
    let format = format.unwrap_or_else(|| {
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            Format::Github
        } else {
            Format::Pretty
        }
    });
    let mut out = std::io::stdout().lock();
    if quiet {
        output::render_quiet(&mut out, format, outcome, &root.to_string_lossy())?;
    } else {
        output::render(&mut out, format, outcome, &root.to_string_lossy())?;
    }
    let failed =
        outcome.count(Severity::Error) > 0 || (deny_warnings && outcome.count(Severity::Warn) > 0);
    Ok(if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}
