use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use serde_json::Value as Json;
use serde_yaml_ng::Value as Yaml;

use super::config::GIT_HOOKS;
use super::config::{Conventional, HookCommand, HookConfig, Hooks, Skip, SkipWhen};
use super::git;
use crate::config;

#[derive(Debug)]
enum Source {
    Path(PathBuf),
    PackageKey(&'static str),
    PrepareScript,
    HooksPath,
}

#[derive(Debug, Default)]
pub(crate) struct Migration {
    pub(crate) hooks: Hooks,
    pub(crate) notes: Vec<String>,
    pub(crate) imported: Vec<String>,
    sources: Vec<Source>,
}

impl Migration {
    fn hook(&mut self, name: &str) -> &mut HookConfig {
        self.hooks.entry(name.to_owned()).or_default()
    }

    fn command(&mut self, hook: &str, command: HookCommand) {
        self.hook(hook).commands.push(command);
    }

    fn conventional(&mut self, hook: &str) {
        self.hook(hook).conventional = Some(Conventional::Enabled(true));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Mapped {
    Command(String),
    LintStaged,
    Conventional,
    Unknown,
}

const ESLINT_CONFIGS: &[&str] = &[
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.cjs",
    "eslint.config.ts",
    ".eslintrc.js",
    ".eslintrc.cjs",
    ".eslintrc.json",
    ".eslintrc.yaml",
    ".eslintrc.yml",
    ".eslintrc",
];

const RUNNERS: &[&[&str]] = &[
    &["npm", "exec", "--"],
    &["npm", "exec"],
    &["npm", "run"],
    &["pnpm", "exec"],
    &["pnpm", "dlx"],
    &["pnpm", "run"],
    &["pnpm"],
    &["yarn", "run"],
    &["yarn", "dlx"],
    &["yarn"],
    &["bun", "run"],
    &["bun", "x"],
    &["bunx"],
    &["npx"],
    &["uv", "run"],
    &["uvx"],
    &["poetry", "run"],
    &["pipx", "run"],
];

fn strip_runner<'a>(tokens: &'a [&'a str]) -> &'a [&'a str] {
    let mut rest = tokens;
    for runner in RUNNERS {
        if rest.len() > runner.len() && rest.starts_with(runner) {
            rest = rest.get(runner.len()..).unwrap_or_default();
            break;
        }
    }
    while let [first, tail @ ..] = rest
        && matches!(*first, "--" | "--no" | "--no-install" | "-y" | "--yes")
    {
        rest = tail;
    }
    rest
}

fn has(args: &[&str], flags: &[&str]) -> bool {
    args.iter().any(|arg| flags.contains(arg))
}

fn positional<'a>(args: &[&'a str]) -> Vec<&'a str> {
    args.iter()
        .copied()
        .filter(|arg| !arg.starts_with('-'))
        .collect()
}

fn with_files(base: &str, args: &[&str], files: &str) -> String {
    let paths = positional(args);
    let target = if paths.is_empty() {
        files.to_owned()
    } else {
        paths.join(" ")
    };
    if target.is_empty() {
        base.to_owned()
    } else {
        format!("{base} {target}")
    }
}

fn map_tool(line: &str, files: &str) -> Mapped {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let tokens = strip_runner(&tokens);
    let Some((tool, args)) = tokens.split_first() else {
        return Mapped::Unknown;
    };
    let tool = tool.rsplit('/').next().unwrap_or(tool);
    match tool {
        "lint-staged" => Mapped::LintStaged,
        "commitlint" | "cz" | "commitizen" | "conventional-pre-commit" => Mapped::Conventional,
        "prettier" => {
            let check = has(args, &["--check", "-c", "--list-different", "-l"]);
            let base = if check {
                "rasp fmt --check"
            } else {
                "rasp fmt"
            };
            Mapped::Command(with_files(base, args, files))
        }
        "eslint" | "oxlint" => {
            let base = if has(args, &["--fix"]) {
                "rasp lint --fix"
            } else {
                "rasp lint"
            };
            Mapped::Command(with_files(base, args, files))
        }
        "biome" => {
            let (sub, rest) = args
                .split_first()
                .map_or(("check", &[][..]), |(s, r)| (*s, r));
            let applies = has(rest, &["--write", "--apply", "--apply-unsafe", "--fix"]);
            let lint_cmd = if applies {
                "rasp lint --fix"
            } else {
                "rasp lint"
            };
            let fmt_cmd = if applies {
                "rasp fmt"
            } else {
                "rasp fmt --check"
            };
            Mapped::Command(match sub {
                "format" => with_files(fmt_cmd, rest, files),
                "lint" => with_files(lint_cmd, rest, files),
                _ => format!(
                    "{} && {}",
                    with_files(lint_cmd, rest, files),
                    with_files(fmt_cmd, rest, files)
                ),
            })
        }
        "ruff" => {
            let (sub, rest) = match args.split_first() {
                Some((sub, rest)) if !sub.starts_with('-') => (*sub, rest),
                _ => ("check", args),
            };
            let check = has(rest, &["--check", "--diff"]);
            Mapped::Command(match sub {
                "format" if check => with_files("rasp fmt --check", rest, files),
                "format" => with_files("rasp fmt", rest, files),
                _ if has(rest, &["--fix"]) => with_files("rasp lint --fix", rest, files),
                _ => with_files("rasp lint", rest, files),
            })
        }
        "black" => Mapped::Command(with_files(
            if has(args, &["--check"]) {
                "rasp fmt --check"
            } else {
                "rasp fmt"
            },
            args,
            files,
        )),
        "isort" => Mapped::Command(with_files(
            if has(args, &["--check-only", "--check", "-c", "--diff"]) {
                "rasp lint --select I"
            } else {
                "rasp lint --fix --select I"
            },
            args,
            files,
        )),
        "flake8" | "pylint" | "shellcheck" | "hadolint" | "actionlint" => {
            Mapped::Command(with_files("rasp lint", args, files))
        }
        "typos" | "codespell" | "cspell" => Mapped::Command(with_files("rasp spell", args, files)),
        _ => Mapped::Unknown,
    }
}

fn read(path: &Path) -> Result<Option<String>> {
    match crate::engine::read_text(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn package_json(top: &Path) -> Result<Option<Json>> {
    read(&top.join("package.json"))?
        .map(|text| serde_json::from_str(&text).context("invalid package.json"))
        .transpose()
}

fn lint_staged_config(top: &Path, migration: &mut Migration) -> Result<Option<(Json, Source)>> {
    if let Some(value) = package_json(top)?.and_then(|p| p.get("lint-staged").cloned()) {
        return Ok(Some((value, Source::PackageKey("lint-staged"))));
    }
    for name in [
        ".lintstagedrc",
        ".lintstagedrc.json",
        ".lintstagedrc.yaml",
        ".lintstagedrc.yml",
    ] {
        let path = top.join(name);
        if let Some(text) = read(&path)? {
            let value: Json = serde_json::from_str(&text).or_else(|_| {
                serde_yaml_ng::from_str(&text).with_context(|| format!("invalid {name}"))
            })?;
            return Ok(Some((value, Source::Path(path))));
        }
    }
    for name in [
        ".lintstagedrc.js",
        ".lintstagedrc.mjs",
        ".lintstagedrc.cjs",
        "lint-staged.config.js",
        "lint-staged.config.mjs",
        "lint-staged.config.cjs",
        "lint-staged.config.ts",
    ] {
        if top.join(name).exists() {
            migration.notes.push(format!(
                "{name} is JavaScript, which cannot be read statically; port its tasks by hand"
            ));
        }
    }
    Ok(None)
}

fn lint_staged(top: &Path, migration: &mut Migration, hook: &str) -> Result<()> {
    let Some((config, source)) = lint_staged_config(top, migration)? else {
        migration
            .notes
            .push("lint-staged is called but no lint-staged config was found".to_owned());
        return Ok(());
    };
    let Some(map) = config.as_object() else {
        migration
            .notes
            .push("the lint-staged config is not an object of glob to commands".to_owned());
        return Ok(());
    };
    for (glob, tasks) in map {
        let tasks: Vec<&str> = match tasks {
            Json::String(task) => vec![task.as_str()],
            Json::Array(items) => items.iter().filter_map(Json::as_str).collect(),
            _ => {
                migration.notes.push(format!(
                    "lint-staged task for `{glob}` is not a command string; port it by hand"
                ));
                continue;
            }
        };
        if glob.contains("!(") || glob.contains("+(") || glob.contains("@(") {
            migration.notes.push(format!(
                "lint-staged glob `{glob}` uses extglob syntax, which rasp globs do not support"
            ));
        }
        for task in tasks {
            let run = match map_tool(task, "{staged_files}") {
                Mapped::Command(run) => run,
                _ => format!("{task} {{staged_files}}"),
            };
            migration.command(
                hook,
                HookCommand {
                    run,
                    glob: vec![glob.clone()],
                    ..HookCommand::default()
                },
            );
        }
    }
    migration.hook(hook).stage_fixed = Some(true);
    migration.imported.push("lint-staged".to_owned());
    migration.sources.push(source);
    Ok(())
}

fn shell_line(top: &Path, migration: &mut Migration, hook: &str, line: &str) -> Result<()> {
    for part in line.split("&&").map(str::trim).filter(|p| !p.is_empty()) {
        match map_tool(part, "") {
            Mapped::LintStaged => lint_staged(top, migration, hook)?,
            Mapped::Conventional => migration.conventional(hook),
            Mapped::Command(run) => migration.command(
                hook,
                HookCommand {
                    run,
                    ..HookCommand::default()
                },
            ),
            Mapped::Unknown => migration.command(
                hook,
                HookCommand {
                    run: part.to_owned(),
                    ..HookCommand::default()
                },
            ),
        }
    }
    Ok(())
}

const COMPOUND: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "function", "{", "}",
];

fn husky(top: &Path, migration: &mut Migration) -> Result<()> {
    let dir = top.join(".husky");
    if !dir.is_dir() {
        return Ok(());
    }
    let mut found = false;
    for name in GIT_HOOKS {
        let Some(text) = read(&dir.join(name))? else {
            continue;
        };
        found = true;
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter(|line| !line.contains("husky.sh"))
            .collect();
        let compound = lines.iter().any(|line| {
            line.ends_with('\\')
                || line.contains("<<")
                || line
                    .split_whitespace()
                    .next()
                    .is_some_and(|word| COMPOUND.contains(&word) || word.ends_with("()"))
        });
        if compound {
            migration.command(
                name,
                HookCommand {
                    name: Some(format!("husky {name}")),
                    run: lines.join("\n"),
                    ..HookCommand::default()
                },
            );
            continue;
        }
        for line in lines {
            shell_line(top, migration, name, line)?;
        }
    }
    if found {
        migration.imported.push(".husky".to_owned());
        migration.sources.push(Source::Path(dir));
        if git::config(top, "core.hooksPath")
            .is_some_and(|p| p.trim_start_matches("./").starts_with(".husky"))
        {
            migration.sources.push(Source::HooksPath);
        }
        if package_json(top)?
            .and_then(|p| {
                p.pointer("/scripts/prepare")
                    .and_then(Json::as_str)
                    .map(str::to_owned)
            })
            .is_some_and(|prepare| prepare.trim().starts_with("husky"))
        {
            migration.sources.push(Source::PrepareScript);
        }
    }
    Ok(())
}

fn simple_git_hooks(top: &Path, migration: &mut Migration) -> Result<()> {
    let mut config = package_json(top)?
        .and_then(|p| p.get("simple-git-hooks").cloned())
        .map(|value| (value, Source::PackageKey("simple-git-hooks")));
    for name in [".simple-git-hooks.json", "simple-git-hooks.json"] {
        let path = top.join(name);
        if config.is_none()
            && let Some(text) = read(&path)?
        {
            config = Some((
                serde_json::from_str(&text).with_context(|| format!("invalid {name}"))?,
                Source::Path(path),
            ));
        }
    }
    for name in [
        ".simple-git-hooks.js",
        ".simple-git-hooks.cjs",
        "simple-git-hooks.js",
        "simple-git-hooks.cjs",
    ] {
        if top.join(name).exists() {
            migration.notes.push(format!(
                "{name} is JavaScript, which cannot be read statically; port its hooks by hand"
            ));
        }
    }
    let Some((value, source)) = config else {
        return Ok(());
    };
    let Some(map) = value.as_object() else {
        bail!("simple-git-hooks config is not an object");
    };
    for (hook, command) in map {
        if hook == "preserveUnused" {
            continue;
        }
        let Some(command) = command.as_str() else {
            continue;
        };
        if !GIT_HOOKS.contains(&hook.as_str()) {
            migration
                .notes
                .push(format!("simple-git-hooks entry `{hook}` is not a git hook"));
            continue;
        }
        for line in command.lines().map(str::trim).filter(|l| !l.is_empty()) {
            shell_line(top, migration, hook, line)?;
        }
    }
    migration.imported.push("simple-git-hooks".to_owned());
    migration.sources.push(source);
    migration.notes.push(
        "simple-git-hooks wrote scripts into the git hooks directory; run `rasp hooks install --force` to replace them".to_owned(),
    );
    Ok(())
}

fn yaml_str(value: &Yaml, key: &str) -> Option<String> {
    value.get(key).and_then(|v| match v {
        Yaml::String(s) => Some(s.clone()),
        Yaml::Number(n) => Some(n.to_string()),
        Yaml::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}

fn yaml_list(value: &Yaml, key: &str) -> Vec<String> {
    match value.get(key) {
        Some(Yaml::String(s)) => vec![s.clone()],
        Some(Yaml::Sequence(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn lefthook_run(run: &str) -> String {
    match map_tool(run, "{files}") {
        Mapped::Command(mapped) => mapped,
        _ => run.to_owned(),
    }
}

fn lefthook_command(
    migration: &mut Migration,
    hook: &str,
    name: Option<String>,
    spec: &Yaml,
    script_dir: &str,
) {
    let run = if let Some(run) = yaml_str(spec, "run") {
        if matches!(map_tool(&run, ""), Mapped::Conventional) {
            migration.conventional(hook);
            return;
        }
        lefthook_run(&run)
    } else if let Some(script) = yaml_str(spec, "script") {
        let runner = yaml_str(spec, "runner").unwrap_or_else(|| "sh".to_owned());
        format!("{runner} {script_dir}/{hook}/{script} {{0}}")
    } else {
        migration.notes.push(format!(
            "lefthook {hook} job {} has no run or script; groups need porting by hand",
            name.as_deref().unwrap_or("(unnamed)")
        ));
        return;
    };
    let mut command = HookCommand {
        name,
        run,
        glob: yaml_list(spec, "glob"),
        root: yaml_str(spec, "root"),
        ..HookCommand::default()
    };
    match spec.get("exclude") {
        Some(Yaml::String(regex)) => command.exclude_regex = Some(regex.clone()),
        Some(Yaml::Sequence(_)) => command.exclude = yaml_list(spec, "exclude"),
        _ => {}
    }
    if let Some(Yaml::Mapping(env)) = spec.get("env") {
        for (key, value) in env {
            if let (Some(key), Some(value)) = (key.as_str(), value.as_str()) {
                drop(command.env.insert(key.to_owned(), value.to_owned()));
            }
        }
    }
    if let Some(Yaml::Bool(stage)) = spec.get("stage_fixed") {
        command.stage_fixed = Some(*stage);
    }
    command.skip = lefthook_skip(migration, spec);
    migration.command(hook, command);
}

fn lefthook_skip(migration: &mut Migration, spec: &Yaml) -> Option<Skip> {
    match spec.get("skip") {
        Some(Yaml::Bool(skip)) => Some(Skip::Always(*skip)),
        Some(Yaml::String(one)) => lefthook_skip_list(migration, std::slice::from_ref(one)),
        Some(Yaml::Sequence(items)) => {
            let names: Vec<String> = items
                .iter()
                .filter_map(|item| {
                    if item.as_str().is_none() {
                        migration.notes.push(
                            "lefthook skip conditions on refs or commands were dropped".to_owned(),
                        );
                    }
                    item.as_str().map(str::to_owned)
                })
                .collect();
            lefthook_skip_list(migration, &names)
        }
        _ => None,
    }
}

fn lefthook_skip_list(migration: &mut Migration, names: &[String]) -> Option<Skip> {
    let when: Vec<SkipWhen> = names
        .iter()
        .filter_map(|name| match name.as_str() {
            "merge" => Some(SkipWhen::Merge),
            "rebase" => Some(SkipWhen::Rebase),
            other => {
                migration
                    .notes
                    .push(format!("lefthook skip condition `{other}` was dropped"));
                None
            }
        })
        .collect();
    (!when.is_empty()).then_some(Skip::When(when))
}

fn lefthook(top: &Path, migration: &mut Migration) -> Result<()> {
    let names = [
        "lefthook.yml",
        ".lefthook.yml",
        "lefthook.yaml",
        ".lefthook.yaml",
        ".config/lefthook.yml",
        ".config/lefthook.yaml",
    ];
    let Some((path, text)) = names
        .iter()
        .map(|name| top.join(name))
        .find_map(|path| read(&path).ok().flatten().map(|text| (path, text)))
    else {
        return Ok(());
    };
    let doc: Yaml =
        serde_yaml_ng::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
    let script_dir = yaml_str(&doc, "source_dir")
        .unwrap_or_else(|| ".lefthook".to_owned())
        .trim_end_matches('/')
        .to_owned();
    let Some(map) = doc.as_mapping() else {
        bail!("{} is not a mapping", path.display());
    };
    for (key, spec) in map {
        let Some(hook) = key.as_str() else { continue };
        if !GIT_HOOKS.contains(&hook) {
            continue;
        }
        let parallel = matches!(spec.get("parallel"), Some(Yaml::Bool(true)));
        let piped = matches!(spec.get("piped"), Some(Yaml::Bool(true)));
        {
            let entry = migration.hook(hook);
            entry.parallel = parallel;
            if parallel || !piped {
                entry.fail_fast = Some(piped);
            }
        }
        if let Some(Yaml::Mapping(commands)) = spec.get("commands") {
            let mut ordered: Vec<(Option<i64>, String, &Yaml)> = commands
                .iter()
                .filter_map(|(name, spec)| {
                    let priority = spec.get("priority").and_then(Yaml::as_i64);
                    name.as_str().map(|n| (priority, n.to_owned(), spec))
                })
                .collect();
            ordered.sort_by_key(|(priority, _, _)| priority.unwrap_or(i64::MAX));
            for (_, name, spec) in ordered {
                lefthook_command(migration, hook, Some(name), spec, &script_dir);
            }
        }
        if let Some(Yaml::Sequence(jobs)) = spec.get("jobs") {
            for job in jobs {
                lefthook_command(migration, hook, yaml_str(job, "name"), job, &script_dir);
            }
        }
        if let Some(Yaml::Mapping(scripts)) = spec.get("scripts") {
            for (file, spec) in scripts {
                let Some(file) = file.as_str() else { continue };
                let runner = yaml_str(spec, "runner").unwrap_or_else(|| "sh".to_owned());
                let mut command = HookCommand {
                    name: Some(file.to_owned()),
                    run: format!("{runner} {script_dir}/{hook}/{file} {{0}}"),
                    ..HookCommand::default()
                };
                command.skip = lefthook_skip(migration, spec);
                migration.command(hook, command);
            }
            migration.notes.push(format!(
                "lefthook scripts still live in {script_dir}/{hook}; keep that directory"
            ));
        }
    }
    migration.imported.push(
        path.strip_prefix(top)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned(),
    );
    migration.sources.push(Source::Path(path));
    for local in ["lefthook-local.yml", ".lefthook-local.yml"] {
        if top.join(local).exists() {
            migration.notes.push(format!(
                "{local} holds personal overrides and was not imported"
            ));
        }
    }
    Ok(())
}

fn type_globs(types: &[String]) -> Vec<String> {
    let mut globs = Vec::new();
    for kind in types {
        let patterns: &[&str] = match kind.as_str() {
            "python" => &["*.py", "*.pyi"],
            "pyi" => &["*.pyi"],
            "javascript" => &["*.js", "*.mjs", "*.cjs"],
            "jsx" => &["*.jsx"],
            "ts" => &["*.ts", "*.mts", "*.cts"],
            "tsx" => &["*.tsx"],
            "json" => &["*.json"],
            "yaml" => &["*.yaml", "*.yml"],
            "toml" => &["*.toml"],
            "markdown" => &["*.md", "*.markdown"],
            "rust" => &["*.rs"],
            "go" => &["*.go"],
            "shell" | "bash" | "sh" => &["*.sh", "*.bash"],
            "css" => &["*.css"],
            "scss" => &["*.scss"],
            "html" => &["*.html", "*.htm"],
            "vue" => &["*.vue"],
            "svelte" => &["*.svelte"],
            "graphql" => &["*.graphql", "*.gql"],
            _ => &[],
        };
        globs.extend(patterns.iter().map(|p| (*p).to_owned()));
    }
    globs
}

fn rasp_check(rule: &str, fix: bool) -> String {
    if fix {
        format!("rasp check --fix --rule {rule} {{files}}")
    } else {
        format!("rasp check --rule {rule} {{files}}")
    }
}

fn known_pre_commit(id: &str, args: &[String]) -> Option<Mapped> {
    let joined = args
        .iter()
        .filter(|arg| arg.starts_with('-'))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let line = |tool: &str| format!("{tool} {joined}");
    Some(match id {
        "ruff" | "ruff-check" => map_tool(&line("ruff check"), "{files}"),
        "ruff-format" => map_tool(&line("ruff format"), "{files}"),
        "prettier" => map_tool(&line("prettier --write"), "{files}"),
        "eslint" => map_tool(&line("eslint"), "{files}"),
        "biome-check" | "biome-ci" => map_tool("biome check --write", "{files}"),
        "biome-format" => map_tool("biome format --write", "{files}"),
        "biome-lint" => map_tool("biome lint --write", "{files}"),
        "black" => map_tool(&line("black"), "{files}"),
        "isort" => map_tool(&line("isort"), "{files}"),
        "flake8" => map_tool("flake8", "{files}"),
        "typos" | "codespell" => Mapped::Command("rasp spell {files}".to_owned()),
        "trailing-whitespace" => Mapped::Command(rasp_check("trailing-whitespace", true)),
        "end-of-file-fixer" => Mapped::Command(rasp_check("final-newline", true)),
        "mixed-line-ending" => Mapped::Command(rasp_check("no-crlf", true)),
        "check-merge-conflict" => Mapped::Command(rasp_check("conflict-markers", false)),
        "check-json" => Mapped::Command(rasp_check("json-syntax", false)),
        "check-toml" => Mapped::Command(rasp_check("toml-syntax", false)),
        "detect-private-key" | "detect-aws-credentials" => {
            Mapped::Command(rasp_check("secrets", false))
        }
        "check-added-large-files" => Mapped::Command(rasp_check("max-file-size", false)),
        "conventional-pre-commit" | "commitizen" | "commitlint" => Mapped::Conventional,
        _ => return None,
    })
}

fn stage_hook(stage: &str) -> Option<&'static str> {
    Some(match stage {
        "commit" | "pre-commit" => "pre-commit",
        "push" | "pre-push" => "pre-push",
        "merge-commit" | "pre-merge-commit" => "pre-merge-commit",
        "commit-msg" => "commit-msg",
        "prepare-commit-msg" => "prepare-commit-msg",
        "post-checkout" => "post-checkout",
        "post-commit" => "post-commit",
        "post-merge" => "post-merge",
        "post-rewrite" => "post-rewrite",
        "pre-rebase" => "pre-rebase",
        _ => return None,
    })
}

fn pre_commit(top: &Path, migration: &mut Migration) -> Result<()> {
    let path = top.join(".pre-commit-config.yaml");
    let Some(text) = read(&path)? else {
        return Ok(());
    };
    let doc: Yaml = serde_yaml_ng::from_str(&text).context("invalid .pre-commit-config.yaml")?;
    let default_stages = {
        let stages = yaml_list(&doc, "default_stages");
        if stages.is_empty() {
            vec!["pre-commit".to_owned()]
        } else {
            stages
        }
    };
    let global_files = yaml_str(&doc, "files");
    let global_exclude = yaml_str(&doc, "exclude");
    let repos = doc
        .get("repos")
        .and_then(Yaml::as_sequence)
        .cloned()
        .unwrap_or_default();
    let mut delegated: Vec<String> = Vec::new();
    for repo in &repos {
        let url = yaml_str(repo, "repo").unwrap_or_default();
        let hooks = repo
            .get("hooks")
            .and_then(Yaml::as_sequence)
            .cloned()
            .unwrap_or_default();
        for spec in &hooks {
            let Some(id) = yaml_str(spec, "id") else {
                continue;
            };
            if url == "meta" {
                migration.notes.push(format!(
                    "pre-commit meta hook `{id}` has no rasp equivalent"
                ));
                continue;
            }
            let mut stages = yaml_list(spec, "stages");
            if stages.is_empty() {
                stages.clone_from(&default_stages);
            }
            let args = yaml_list(spec, "args");
            let mut types = yaml_list(spec, "types_or");
            types.extend(yaml_list(spec, "types"));
            let pass_filenames = !matches!(spec.get("pass_filenames"), Some(Yaml::Bool(false)));
            let always = matches!(spec.get("always_run"), Some(Yaml::Bool(true)));
            let local = url == "local";
            let mapped = if local {
                None
            } else {
                known_pre_commit(&id, &args)
            };
            for stage in &stages {
                let Some(hook) = stage_hook(stage) else {
                    migration.notes.push(format!(
                        "pre-commit hook `{id}` in stage `{stage}` was not imported"
                    ));
                    continue;
                };
                let run = match &mapped {
                    Some(Mapped::Conventional) => {
                        migration.conventional(hook);
                        continue;
                    }
                    Some(Mapped::Command(run)) => run.clone(),
                    _ if local => {
                        let entry = yaml_str(spec, "entry").unwrap_or_else(|| id.clone());
                        let mut run = entry;
                        for arg in &args {
                            run.push(' ');
                            run.push_str(&super::run::quote(arg));
                        }
                        if pass_filenames && !always {
                            run.push_str(" {files}");
                        }
                        run
                    }
                    _ => delegate(&mut delegated, &id, stage),
                };
                let filters = local || matches!(mapped, Some(Mapped::Command(_)));
                let command = HookCommand {
                    name: Some(id.clone()),
                    run,
                    glob: if filters && !always {
                        type_globs(&types)
                    } else {
                        Vec::new()
                    },
                    regex: if filters && !always {
                        yaml_str(spec, "files").or_else(|| global_files.clone())
                    } else {
                        None
                    },
                    exclude_regex: if filters {
                        yaml_str(spec, "exclude").or_else(|| global_exclude.clone())
                    } else {
                        None
                    },
                    ..HookCommand::default()
                };
                migration.command(hook, command);
            }
        }
    }
    migration
        .imported
        .push(".pre-commit-config.yaml".to_owned());
    retire(migration, path, &delegated);
    if pre_commit_scripts_installed(top) {
        migration.notes.push(
            "pre-commit wrote scripts into the git hooks directory; run `rasp hooks install --force` to replace them".to_owned(),
        );
    }
    Ok(())
}

fn delegate(delegated: &mut Vec<String>, id: &str, stage: &str) -> String {
    if !delegated.iter().any(|known| known == id) {
        delegated.push(id.to_owned());
    }
    format!("pre-commit run {id} --hook-stage {stage} --files {{files}}")
}

fn retire(migration: &mut Migration, path: PathBuf, delegated: &[String]) {
    if delegated.is_empty() {
        migration.sources.push(Source::Path(path));
        return;
    }
    migration.notes.push(format!(
        "kept .pre-commit-config.yaml for the hooks that still run through pre-commit: {}",
        delegated
            .iter()
            .map(|id| format!("`{id}`"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
}

fn pre_commit_scripts_installed(top: &Path) -> bool {
    let Ok(entries) = git::hooks_dir(top).and_then(|dir| Ok(std::fs::read_dir(dir)?)) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|entry| {
        std::fs::read_to_string(entry.path())
            .is_ok_and(|text| text.contains("File generated by pre-commit"))
    })
}

pub(crate) fn collect(top: &Path) -> Result<Migration> {
    let mut migration = Migration::default();
    husky(top, &mut migration)?;
    lefthook(top, &mut migration)?;
    pre_commit(top, &mut migration)?;
    simple_git_hooks(top, &mut migration)?;
    if !migration.imported.iter().any(|i| i == "lint-staged")
        && migration.hooks.is_empty()
        && lint_staged_config(top, &mut Migration::default())?.is_some()
    {
        lint_staged(top, &mut migration, "pre-commit")?;
    }
    for hook in migration.hooks.values_mut() {
        if hook.stage_fixed == Some(true) {
            hook.stage_fixed = None;
        }
    }
    let lints = migration
        .hooks
        .values()
        .flat_map(|hook| &hook.commands)
        .any(|command| command.run.starts_with("rasp lint"));
    if lints
        && !top.join(".oxlintrc.json").is_file()
        && let Some(eslint) = ESLINT_CONFIGS.iter().find(|name| top.join(name).is_file())
    {
        migration.notes.push(format!(
            "rasp lint reads .oxlintrc.json, not {eslint}; run `rasp config migrate` to import its rules"
        ));
    }
    let formats = migration
        .hooks
        .values()
        .flat_map(|hook| &hook.commands)
        .any(|command| command.run.starts_with("rasp fmt"));
    if formats && configures_black(top) && !configures_ruff(top) {
        migration.notes.push(
            "rasp fmt formats Python with ruff, which reads [tool.ruff], not [tool.black]; run `rasp config migrate` to import its settings".to_owned(),
        );
    }
    Ok(migration)
}

fn configures_tool(top: &Path, name: &str) -> bool {
    std::fs::read_to_string(top.join("pyproject.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .is_some_and(|table| table.get("tool").and_then(|tool| tool.get(name)).is_some())
}

fn configures_black(top: &Path) -> bool {
    configures_tool(top, "black")
}

fn configures_ruff(top: &Path) -> bool {
    top.join("ruff.toml").is_file()
        || top.join(".ruff.toml").is_file()
        || configures_tool(top, "ruff")
}

#[derive(serde::Serialize)]
struct Wrapper<'a> {
    hooks: &'a Hooks,
}

pub(crate) fn render(hooks: &Hooks) -> Result<String> {
    Ok(toml::to_string(&Wrapper { hooks })?)
}

fn cleanup(top: &Path, sources: &[Source], out: &mut impl std::io::Write) -> Result<()> {
    let mut package_keys = Vec::new();
    let mut prepare = false;
    for source in sources {
        match source {
            Source::Path(path) if path.is_dir() => {
                std::fs::remove_dir_all(path)?;
                writeln!(out, "removed {}", shown(top, path))?;
            }
            Source::Path(path) => {
                if path.exists() {
                    std::fs::remove_file(path)?;
                    writeln!(out, "removed {}", shown(top, path))?;
                }
            }
            Source::PackageKey(key) => package_keys.push(*key),
            Source::PrepareScript => prepare = true,
            Source::HooksPath => {
                drop(git::output(top, &["config", "--unset", "core.hooksPath"])?);
                writeln!(out, "unset core.hooksPath")?;
            }
        }
    }
    if package_keys.is_empty() && !prepare {
        return Ok(());
    }
    let path = top.join("package.json");
    let Some(mut package) = package_json(top)? else {
        return Ok(());
    };
    if let Some(map) = package.as_object_mut() {
        for key in package_keys {
            if map.remove(key).is_some() {
                writeln!(out, "removed `{key}` from package.json")?;
            }
        }
        if prepare
            && let Some(scripts) = map.get_mut("scripts").and_then(Json::as_object_mut)
            && scripts.remove("prepare").is_some()
        {
            writeln!(out, "removed the husky `prepare` script from package.json")?;
        }
    }
    let mut text = serde_json::to_string_pretty(&package)?;
    text.push('\n');
    crate::write::replace(&path, text)?;
    Ok(())
}

fn shown(top: &Path, path: &Path) -> String {
    path.strip_prefix(top)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(crate) fn run(dry_run: bool, remove_sources: bool) -> Result<ExitCode> {
    let top = git::toplevel(&std::env::current_dir()?)?;
    let migration = collect(&top)?;
    let mut out = std::io::stdout().lock();
    if migration.hooks.is_empty() {
        let mut err = std::io::stderr().lock();
        for note in &migration.notes {
            writeln!(err, "note: {note}")?;
        }
        if migration.imported.is_empty() {
            writeln!(
                out,
                "nothing to migrate: no .husky/, lefthook.yml, .pre-commit-config.yaml, simple-git-hooks or lint-staged config found"
            )?;
        } else {
            writeln!(
                out,
                "nothing to migrate: {} has no command rasp can import",
                migration.imported.join(", ")
            )?;
        }
        crate::footer::say("Found nothing to migrate");
        return Ok(ExitCode::SUCCESS);
    }
    let converted = format!(
        "Migrated {}",
        crate::style::plural(migration.hooks.len(), "hook")
    );
    let rendered = render(&migration.hooks)?;
    let target = config::FILE_NAMES
        .iter()
        .map(|name| top.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| top.join("rasp.toml"));
    if dry_run {
        out.write_all(rendered.as_bytes())?;
    } else {
        let existing = read(&target)?.unwrap_or_default();
        let parsed = config::Config::parse(&existing, &target)?;
        if !parsed.hooks.is_empty() {
            bail!(
                "{} already has [hooks]; remove them first or merge by hand (see `rasp hooks migrate --dry-run`)",
                shown(&top, &target)
            );
        }
        let mut text = existing;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&rendered);
        crate::write::replace(&target, text)?;
        writeln!(
            out,
            "imported {} into {}",
            migration.imported.join(", "),
            shown(&top, &target)
        )?;
        for (name, hook) in &migration.hooks {
            let mut line = format!("  {name}: {}", super::config_summary(hook));
            if hook.parallel {
                line.push_str(", parallel");
            }
            writeln!(out, "{line}")?;
        }
    }
    let mut notes = String::new();
    for note in &migration.notes {
        writeln!(notes, "note: {note}")?;
    }
    if dry_run {
        std::io::stderr().lock().write_all(notes.as_bytes())?;
        crate::footer::say_beside_data(converted);
        return Ok(ExitCode::SUCCESS);
    }
    out.write_all(notes.as_bytes())?;
    if remove_sources {
        cleanup(&top, &migration.sources, &mut out)?;
    } else {
        writeln!(
            out,
            "rerun with --remove-sources to delete the old configs, then run `rasp hooks install`"
        )?;
    }
    if remove_sources {
        writeln!(out, "next: run `rasp hooks install --force`")?;
    }
    crate::footer::say(converted);
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{Mapped, known_pre_commit, map_tool};

    #[test]
    fn pre_commit_args_keep_flags_and_drop_their_values() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            known_pre_commit("black", &args(&["--line-length", "100"])),
            Some(Mapped::Command("rasp fmt {files}".to_owned())),
            "black"
        );
        assert_eq!(
            known_pre_commit("isort", &args(&["--profile", "black"])),
            Some(Mapped::Command(
                "rasp lint --fix --select I {files}".to_owned()
            )),
            "isort"
        );
        assert_eq!(
            known_pre_commit("ruff", &args(&["--fix", "--config", "ruff.toml"])),
            Some(Mapped::Command("rasp lint --fix {files}".to_owned())),
            "ruff"
        );
    }

    #[test]
    fn maps_known_tools() {
        let cmd = |line: &str| map_tool(line, "{staged_files}");
        assert_eq!(
            cmd("npx prettier --write"),
            Mapped::Command("rasp fmt {staged_files}".to_owned()),
            "prettier"
        );
        assert_eq!(
            cmd("eslint --fix --max-warnings=0"),
            Mapped::Command("rasp lint --fix {staged_files}".to_owned()),
            "eslint"
        );
        assert_eq!(
            map_tool("pnpm exec ruff format --check src", ""),
            Mapped::Command("rasp fmt --check src".to_owned()),
            "ruff"
        );
        assert_eq!(
            cmd("npx --no -- lint-staged"),
            Mapped::LintStaged,
            "lint-staged"
        );
        assert_eq!(
            cmd("npx --no -- commitlint --edit $1"),
            Mapped::Conventional,
            "commitlint"
        );
        assert_eq!(
            cmd("isort src"),
            Mapped::Command("rasp lint --fix --select I src".to_owned()),
            "isort"
        );
        assert_eq!(
            cmd("isort --check-only"),
            Mapped::Command("rasp lint --select I {staged_files}".to_owned()),
            "isort check"
        );
        assert_eq!(
            cmd("shellcheck {staged_files}"),
            Mapped::Command("rasp lint {staged_files}".to_owned()),
            "shellcheck"
        );
        assert_eq!(cmd("cargo test"), Mapped::Unknown, "other");
        assert_eq!(
            map_tool("biome check --write", "{files}"),
            Mapped::Command("rasp lint --fix {files} && rasp fmt {files}".to_owned()),
            "biome"
        );
    }
}
