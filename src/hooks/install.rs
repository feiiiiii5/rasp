use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use serde_json::json;

use super::config::{GIT_HOOKS, Hooks};
use super::git;
use super::run::quote;
use crate::config;

pub(crate) const MARKER: &str = ": rasp-managed-hook";
const BACKUP: &str = ".pre-rasp";

pub(crate) fn script(hook: &str) -> String {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|path| path.canonicalize().ok())
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .map(|path| {
            path.strip_prefix("//?/")
                .map_or_else(|| path.clone(), str::to_owned)
        });
    let mut text = format!("#!/bin/sh\n{MARKER}\n");
    _ = writeln!(
        text,
        "if [ -n \"$RASP_BIN\" ]; then exec \"$RASP_BIN\" hooks run {hook} \"$@\"; fi"
    );
    if let Some(exe) = exe {
        let quoted = quote(&exe);
        _ = writeln!(
            text,
            "if [ -x {quoted} ]; then exec {quoted} hooks run {hook} \"$@\"; fi"
        );
    }
    _ = writeln!(
        text,
        "if command -v rasp >/dev/null 2>&1; then exec rasp hooks run {hook} \"$@\"; fi"
    );
    _ = writeln!(
        text,
        "echo \"rasp: not found on PATH, skipping the {hook} hook\" >&2\nexit 0"
    );
    text
}

pub(crate) fn managed(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.lines().any(|line| line == MARKER))
}

fn make_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    {
        _ = path;
    }
    Ok(())
}

fn backup_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(BACKUP);
    PathBuf::from(name)
}

fn load(top: &Path) -> Result<Hooks> {
    let loaded = config::load(top, None)?;
    Ok(loaded.config.hooks)
}

fn shown(top: &Path, path: &Path) -> String {
    path.strip_prefix(top)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(crate) fn install(force: bool) -> Result<ExitCode> {
    let top = git::toplevel(&std::env::current_dir()?)?;
    let hooks = load(&top)?;
    let dir = git::hooks_dir(&top)?;
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut out = std::io::stdout().lock();
    if let Some(custom) = git::config(&top, "core.hooksPath") {
        writeln!(out, "core.hooksPath is set to {custom}, installing there")?;
    }
    if hooks.is_empty() {
        writeln!(
            out,
            "no hooks configured; add a [hooks.pre-commit] table to rasp.toml, or run `rasp hooks migrate`"
        )?;
    }
    let mut blocked = Vec::new();
    for name in hooks.keys() {
        let path = dir.join(name);
        if path.exists() && !managed(&path) {
            if force {
                std::fs::rename(&path, backup_of(&path))?;
                writeln!(
                    out,
                    "moved the existing {name} hook to {}",
                    shown(&top, &backup_of(&path))
                )?;
            } else {
                blocked.push(name.clone());
                continue;
            }
        }
        crate::write::replace(&path, script(name))
            .with_context(|| format!("cannot write {}", path.display()))?;
        make_executable(&path)?;
        writeln!(out, "installed {name} -> {}", shown(&top, &path))?;
    }
    for name in GIT_HOOKS {
        let path = dir.join(name);
        if !hooks.contains_key(*name) && managed(&path) {
            std::fs::remove_file(&path)?;
            writeln!(out, "removed {name}, it is no longer configured")?;
            restore_backup(&path, &mut out, &top)?;
        }
    }
    crate::footer::say(format!(
        "Installed {}",
        crate::style::plural(hooks.len() - blocked.len(), "hook")
    ));
    if blocked.is_empty() {
        Ok(ExitCode::SUCCESS)
    } else {
        writeln!(
            out,
            "kept existing hooks not written by rasp: {}; rerun with --force to back them up and replace them, or `rasp hooks migrate` to import them",
            blocked.join(", ")
        )?;
        Ok(ExitCode::from(1))
    }
}

fn restore_backup(path: &Path, out: &mut impl std::io::Write, top: &Path) -> Result<()> {
    let backup = backup_of(path);
    if backup.exists() {
        std::fs::rename(&backup, path)?;
        writeln!(out, "restored {}", shown(top, path))?;
    }
    Ok(())
}

pub(crate) fn uninstall() -> Result<ExitCode> {
    let top = git::toplevel(&std::env::current_dir()?)?;
    let dir = git::hooks_dir(&top)?;
    let mut out = std::io::stdout().lock();
    let mut removed = 0;
    for name in GIT_HOOKS {
        let path = dir.join(name);
        if managed(&path) {
            std::fs::remove_file(&path)?;
            removed += 1;
            writeln!(out, "removed {name}")?;
            restore_backup(&path, &mut out, &top)?;
        }
    }
    if removed == 0 {
        writeln!(out, "no rasp hooks installed in {}", shown(&top, &dir))?;
    }
    crate::footer::say(format!("Removed {}", crate::style::plural(removed, "hook")));
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn list(json_output: bool) -> Result<ExitCode> {
    let top = git::toplevel(&std::env::current_dir()?)?;
    let hooks = load(&top)?;
    let dir = git::hooks_dir(&top)?;
    let mut out = std::io::stdout().lock();
    if json_output {
        let items: Vec<_> = hooks
            .iter()
            .map(|(name, hook)| {
                json!({
                    "hook": name,
                    "installed": managed(&dir.join(name)),
                    "parallel": hook.parallel,
                    "fail_fast": hook.fail_fast.unwrap_or(true),
                    "commands": hook.commands.iter().enumerate().map(|(i, c)| json!({
                        "name": c.label(i),
                        "run": c.run,
                        "glob": c.glob,
                        "exclude": c.exclude,
                        "root": c.root,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&json!({ "hooks_dir": dir, "hooks": items }))?
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    crate::footer::say(format!(
        "Listed {}",
        crate::style::plural(hooks.len(), "hook")
    ));
    if hooks.is_empty() {
        writeln!(out, "no hooks configured in rasp.toml")?;
        return Ok(ExitCode::SUCCESS);
    }
    for (name, hook) in &hooks {
        let installed = if managed(&dir.join(name)) {
            "installed"
        } else {
            "not installed"
        };
        let mode = if hook.parallel {
            "parallel"
        } else {
            "sequential"
        };
        writeln!(out, "{name} ({installed}, {mode})")?;
        if let Some(rules) = hook
            .conventional
            .as_ref()
            .and_then(super::config::Conventional::rules)
        {
            let types = if rules.types.is_empty() {
                "default types".to_owned()
            } else {
                rules.types.join(", ")
            };
            writeln!(out, "  conventional commits ({types})")?;
        }
        for command in &hook.commands {
            let run = command.run.trim();
            let mut line = command
                .name
                .as_ref()
                .map_or_else(|| format!("  {run}"), |name| format!("  {name}: {run}"));
            if !command.glob.is_empty() {
                _ = write!(line, " [glob {}]", command.glob.join(", "));
            }
            if let Some(root) = &command.root {
                _ = write!(line, " [root {root}]");
            }
            writeln!(out, "{line}")?;
        }
    }
    Ok(ExitCode::SUCCESS)
}
