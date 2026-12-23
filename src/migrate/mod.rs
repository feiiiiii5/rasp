mod eslint;
mod ini;
mod python;
mod toml_doc;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub(crate) enum ConfigCommand {
    #[command(
        about = "Import ESLint, Black, isort and Flake8 settings into .oxlintrc.json and ruff's config"
    )]
    Migrate {
        #[arg(long, help = "Print the changes as a diff instead of writing them")]
        dry_run: bool,
        #[arg(
            long,
            help = "Delete each old config, or its section, once every setting in it was imported"
        )]
        remove_sources: bool,
    },
}

pub(crate) fn command(command: &ConfigCommand) -> Result<ExitCode> {
    match *command {
        ConfigCommand::Migrate {
            dry_run,
            remove_sources,
        } => run(dry_run, remove_sources),
    }
}

#[derive(Debug)]
pub(crate) struct Skip {
    what: String,
    why: String,
    lost: bool,
}

#[derive(Debug)]
pub(crate) enum Removal {
    File(PathBuf),
    PackageKey(&'static str),
    Table(PathBuf, Vec<&'static str>),
    IniSection(PathBuf, String),
}

#[derive(Debug)]
pub(crate) struct Source {
    name: String,
    target: String,
    imported: Vec<String>,
    skipped: Vec<Skip>,
    removal: Option<Removal>,
}

impl Source {
    pub(crate) fn new(name: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            target: target.into(),
            imported: Vec::new(),
            skipped: Vec::new(),
            removal: None,
        }
    }

    pub(crate) fn imported(&mut self, item: impl Into<String>) {
        self.imported.push(item.into());
    }

    pub(crate) fn lost(&mut self, what: impl Into<String>, why: impl Into<String>) {
        self.skipped.push(Skip {
            what: what.into(),
            why: why.into(),
            lost: true,
        });
    }

    pub(crate) fn dropped(&mut self, what: impl Into<String>, why: impl Into<String>) {
        self.skipped.push(Skip {
            what: what.into(),
            why: why.into(),
            lost: false,
        });
    }

    fn complete(&self) -> bool {
        self.skipped.iter().all(|skip| !skip.lost)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Files {
    top: PathBuf,
    changed: BTreeMap<PathBuf, Option<String>>,
}

impl Files {
    fn new(top: &Path) -> Self {
        Self {
            top: top.to_path_buf(),
            changed: BTreeMap::new(),
        }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.top.join(name)
    }

    pub(crate) fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.top)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    pub(crate) fn read(&self, path: &Path) -> Result<Option<String>> {
        if let Some(changed) = self.changed.get(path) {
            return Ok(changed.clone());
        }
        match crate::engine::read_text(path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    pub(crate) fn write(&mut self, path: PathBuf, text: String) {
        drop(self.changed.insert(path, Some(text)));
    }

    fn remove(&mut self, path: PathBuf) {
        drop(self.changed.insert(path, None));
    }

    fn format_json(&mut self) {
        let Some(resolver) = crate::config::load(&self.top, None)
            .ok()
            .and_then(|loaded| {
                crate::fmt::Resolver::new(
                    &self.top,
                    &loaded.config.fmt,
                    crate::fmt::Discovery::Auto,
                    &[],
                )
                .ok()
            })
        else {
            return;
        };
        for (path, text) in &mut self.changed {
            let Some(text) = text else {
                continue;
            };
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let rel = path
                .strip_prefix(&self.top)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            if let Ok(Some(formatted)) =
                crate::fmt::format_file(&self.top, &resolver, path, &rel, text, None)
            {
                *text = formatted;
            }
        }
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        let path = self.path(name);
        self.changed
            .get(&path)
            .map_or_else(|| path.is_file(), Option::is_some)
    }
}

fn remove_source(files: &mut Files, removal: &Removal) -> Result<Option<String>> {
    match removal {
        Removal::File(path) => {
            files.remove(path.clone());
            Ok(Some(format!("removed {}", files.shown(path))))
        }
        Removal::PackageKey(key) => {
            let path = files.path("package.json");
            let Some(text) = files.read(&path)? else {
                return Ok(None);
            };
            let mut package: serde_json::Value =
                serde_json::from_str(&text).context("invalid package.json")?;
            let removed = package
                .as_object_mut()
                .and_then(|map| map.shift_remove(*key))
                .is_some();
            if !removed {
                return Ok(None);
            }
            let mut text = serde_json::to_string_pretty(&package)?;
            text.push('\n');
            files.write(path, text);
            Ok(Some(format!("removed `{key}` from package.json")))
        }
        Removal::Table(path, keys) => {
            let Some(text) = files.read(path)? else {
                return Ok(None);
            };
            let mut doc: toml_edit::DocumentMut = text
                .parse()
                .with_context(|| format!("invalid TOML in {}", files.shown(path)))?;
            if !toml_doc::remove(&mut doc, keys) {
                return Ok(None);
            }
            files.write(path.clone(), doc.to_string());
            Ok(Some(format!(
                "removed [{}] from {}",
                keys.join("."),
                files.shown(path)
            )))
        }
        Removal::IniSection(path, section) => {
            let Some(text) = files.read(path)? else {
                return Ok(None);
            };
            let rest = ini::without_section(&text, section);
            if ini::is_empty(&rest) {
                files.remove(path.clone());
                return Ok(Some(format!("removed {}", files.shown(path))));
            }
            files.write(path.clone(), rest);
            Ok(Some(format!(
                "removed [{section}] from {}",
                files.shown(path)
            )))
        }
    }
}

fn report(out: &mut impl std::io::Write, sources: &[Source]) -> Result<()> {
    for source in sources {
        writeln!(out, "{} -> {}", source.name, source.target)?;
        if !source.imported.is_empty() {
            writeln!(out, "  imported {}", source.imported.join(", "))?;
        }
        for skip in &source.skipped {
            let label = if skip.lost {
                "not imported"
            } else {
                "left out"
            };
            writeln!(out, "  {label} {}: {}", skip.what, skip.why)?;
        }
    }
    Ok(())
}

fn diff(files: &Files, out: &mut impl std::io::Write) -> Result<()> {
    for (path, after) in &files.changed {
        let shown = files.shown(path);
        let before = match crate::engine::read_text(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        };
        let after = after.clone().unwrap_or_default();
        let text = similar::TextDiff::from_lines(&before, &after);
        write!(
            out,
            "{}",
            text.unified_diff()
                .context_radius(3)
                .header(&format!("a/{shown}"), &format!("b/{shown}"))
        )?;
    }
    Ok(())
}

fn run(dry_run: bool, remove_sources: bool) -> Result<ExitCode> {
    let top = crate::hooks::toplevel(&std::env::current_dir()?)?;
    let mut files = Files::new(&top);
    let mut sources = Vec::new();
    eslint::import(&mut files, &mut sources)?;
    python::import(&mut files, &mut sources)?;
    if sources.is_empty() {
        crate::footer::say("Found no ESLint, Black, isort or Flake8 config to migrate");
        return Ok(ExitCode::SUCCESS);
    }
    let mut out = std::io::stdout().lock();
    let configs = crate::style::plural(sources.len(), "config");
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    if remove_sources {
        for source in &sources {
            match &source.removal {
                Some(removal) if source.complete() => {
                    removed.extend(remove_source(&mut files, removal)?);
                }
                Some(_) => kept.push(format!(
                    "kept {}: {} not imported",
                    source.name,
                    crate::style::plural(
                        source.skipped.iter().filter(|skip| skip.lost).count(),
                        "setting"
                    )
                )),
                None => {}
            }
        }
    }
    files.format_json();
    if dry_run {
        diff(&files, &mut out)?;
        report(&mut std::io::stderr().lock(), &sources)?;
        crate::footer::say_beside_data(format!("Read {configs}"));
        return Ok(ExitCode::SUCCESS);
    }
    for (path, text) in &files.changed {
        match text {
            Some(text) => crate::write::replace(path, text)
                .with_context(|| format!("cannot write {}", files.shown(path)))?,
            None => std::fs::remove_file(path)
                .with_context(|| format!("cannot remove {}", files.shown(path)))?,
        }
    }
    report(&mut out, &sources)?;
    for line in removed.iter().chain(&kept) {
        writeln!(out, "{line}")?;
    }
    if !remove_sources {
        writeln!(
            out,
            "rerun with --remove-sources to delete the old configs that were fully imported"
        )?;
    }
    crate::footer::say(format!("Migrated {configs}"));
    Ok(ExitCode::SUCCESS)
}
